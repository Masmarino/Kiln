//! Un client du Debug Adapter Protocol : `lldb-dap` pour Rust, un petit adaptateur pour Node et Chrome.

use std::{
    collections::HashMap,
    env,
    io::{self, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
};

use futures::channel::{
    mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
    oneshot,
};
use serde_json::{Value, json};

use crate::lsp::{read_message, write_message};

#[derive(Debug, PartialEq)]
pub enum Event {
    /// L'adaptateur attend les points d'arrêt.
    Initialized,
    Stopped {
        thread: i64,
        reason: String,
    },
    Continued,
    Output(String),
    /// Le programme s'est terminé.
    Exited(i64),
    /// La session est finie.
    Closed,
}

type Pending = Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>>;

pub struct Session {
    outgoing: mpsc::Sender<Value>,
    pending: Pending,
    next: Mutex<i64>,
    child: Mutex<Option<Child>>,
}

fn event(message: &Value) -> Option<Event> {
    let body = &message["body"];
    Some(match message["event"].as_str()? {
        "initialized" => Event::Initialized,
        "stopped" => Event::Stopped {
            thread: body["threadId"].as_i64()?,
            reason: body["reason"].as_str().unwrap_or_default().to_owned(),
        },
        "continued" => Event::Continued,
        "output" if body["category"] != "telemetry" => {
            // Le panneau n'est pas un terminal : les codes de couleur s'y liraient en clair.
            Event::Output(crate::task::strip_ansi(body["output"].as_str()?))
        }
        "exited" => Event::Exited(body["exitCode"].as_i64().unwrap_or_default()),
        "terminated" => Event::Closed,
        _ => return None,
    })
}

impl Session {
    pub fn spawn(adapter: &Path, root: &Path) -> io::Result<(Arc<Self>, UnboundedReceiver<Event>)> {
        Self::spawn_with(adapter, &[], root)
    }

    /// Lance un adaptateur qui demande des arguments (Node : le script de l'adaptateur).
    pub fn spawn_with(
        adapter: &Path,
        args: &[&Path],
        root: &Path,
    ) -> io::Result<(Arc<Self>, UnboundedReceiver<Event>)> {
        let mut child = crate::platform::command(adapter)
            .args(args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other(
                "entrée ou sortie de lldb-dap indisponible",
            ));
        };
        let (session, events) = Self::connect(output, input);
        if let Ok(mut slot) = session.child.lock() {
            *slot = Some(child);
        }
        Ok((session, events))
    }

    /// Delve (`dlv dap`) ne parle que par TCP : on le lance sur un port libre, puis on s'y connecte.
    pub fn spawn_dlv(dlv: &Path, root: &Path) -> io::Result<(Arc<Self>, UnboundedReceiver<Event>)> {
        let mut child = crate::platform::command(dlv)
            .args(["dap", "--listen=127.0.0.1:0"])
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let Some(stdout) = child.stdout.take() else {
            return Err(io::Error::other("sortie de dlv indisponible"));
        };
        let mut lines = std::io::BufRead::lines(BufReader::new(stdout));
        let address = loop {
            match lines.next() {
                Some(Ok(line)) => {
                    if let Some((_, address)) = line.split_once("listening at: ") {
                        break address.trim().to_owned();
                    }
                }
                _ => {
                    child.kill().ok();
                    return Err(io::Error::other("dlv n'a pas annoncé son adresse"));
                }
            }
        };
        let stream = std::net::TcpStream::connect(&address)?;
        let (session, events, extra) = Self::connect_with_sender(stream.try_clone()?, stream);
        // Le programme écrit sur la sortie de dlv : c'est celle du programme déboguée.
        thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                extra
                    .unbounded_send(Event::Output(crate::task::strip_ansi(&line) + "\n"))
                    .ok();
            }
        });
        if let Ok(mut slot) = session.child.lock() {
            *slot = Some(child);
        }
        Ok((session, events))
    }

    pub fn connect(
        output: impl Read + Send + 'static,
        input: impl Write + Send + 'static,
    ) -> (Arc<Self>, UnboundedReceiver<Event>) {
        let (session, events, _) = Self::connect_with_sender(output, input);
        (session, events)
    }

    /// Comme [`connect`](Self::connect), et rend aussi l'émetteur des événements : de quoi en ajouter.
    fn connect_with_sender(
        output: impl Read + Send + 'static,
        mut input: impl Write + Send + 'static,
    ) -> (Arc<Self>, UnboundedReceiver<Event>, UnboundedSender<Event>) {
        let (outgoing, queue) = mpsc::channel::<Value>();
        thread::spawn(move || {
            for message in queue {
                if write_message(&mut input, &message).is_err() {
                    break;
                }
            }
        });
        let pending: Pending = Arc::default();
        let (events, receiver) = unbounded();
        let extra = events.clone();
        let waiting = pending.clone();
        thread::spawn(move || {
            let mut reader = BufReader::new(output);
            while let Ok(Some(message)) = read_message(&mut reader) {
                match message["type"].as_str() {
                    Some("event") => {
                        if let Some(event) = event(&message) {
                            events.unbounded_send(event).ok();
                        }
                    }
                    Some("response") => {
                        let sender = message["request_seq"]
                            .as_i64()
                            .and_then(|seq| waiting.lock().ok()?.remove(&seq));
                        if let Some(sender) = sender {
                            let result = if message["success"] == true {
                                Ok(message["body"].clone())
                            } else {
                                Err(message["body"]["error"]["format"]
                                    .as_str()
                                    .or(message["message"].as_str())
                                    .unwrap_or("erreur")
                                    .to_owned())
                            };
                            sender.send(result).ok();
                        }
                    }
                    _ => {}
                }
            }
            if let Ok(mut waiting) = waiting.lock() {
                waiting.clear();
            }
            events.unbounded_send(Event::Closed).ok();
        });
        let session = Self {
            outgoing,
            pending,
            next: Mutex::new(0),
            child: Mutex::new(None),
        };
        (Arc::new(session), receiver, extra)
    }

    pub fn request(
        &self,
        command: &str,
        arguments: Value,
    ) -> oneshot::Receiver<Result<Value, String>> {
        let (sender, receiver) = oneshot::channel();
        let Ok(mut next) = self.next.lock() else {
            return receiver;
        };
        *next += 1;
        if let Ok(mut pending) = self.pending.lock() {
            pending.insert(*next, sender);
        }
        self.outgoing
            .send(json!({"seq": *next, "type": "request", "command": command, "arguments": arguments}))
            .ok();
        receiver
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.lock()
            && let Some(mut child) = child.take()
        {
            // L'adaptateur arrête le programme qu'il a lancé ; tué net, il le laisserait tourner, et un serveur garderait son port.
            drop(self.request("disconnect", json!({"terminateDebuggee": true})));
            thread::spawn(move || {
                for _ in 0..40 {
                    if !matches!(child.try_wait(), Ok(None)) {
                        return;
                    }
                    thread::sleep(std::time::Duration::from_millis(50));
                }
                child.kill().ok();
                child.wait().ok();
            });
        }
    }
}

/// `RSDEV_LLDB_DAP`, sinon celui des outils Xcode.
pub fn find_adapter() -> Option<PathBuf> {
    if let Some(path) = env::var_os("RSDEV_LLDB_DAP") {
        return Some(path.into());
    }
    if !cfg!(target_os = "macos") {
        // Les distributions le nomment souvent avec la version de LLVM.
        return ["lldb-dap", "lldb-dap-20", "lldb-dap-19", "lldb-dap-18"]
            .iter()
            .find_map(|name| crate::lsp::find_program(name));
    }
    let output = crate::platform::command("xcrun")
        .args(["-f", "lldb-dap"])
        .output()
        .ok()?;
    let path = PathBuf::from(String::from_utf8(output.stdout).ok()?.trim());
    path.is_file().then_some(path)
}

/// Les commandes qui apprennent à lldb à afficher les types de Rust, comme le fait `rust-lldb`.
pub fn rust_commands(root: &Path) -> Vec<String> {
    let sysroot = crate::platform::command("rustc")
        .current_dir(root)
        .args(["--print", "sysroot"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok());
    let Some(sysroot) = sysroot else {
        return Vec::new();
    };
    let etc = Path::new(sysroot.trim()).join("lib/rustlib/etc");
    let lookup = etc.join("lldb_lookup.py");
    if !lookup.is_file() {
        return Vec::new();
    }
    let mut commands = vec![format!("command script import \"{}\"", lookup.display())];
    // Les Rust plus anciens rangent l'enregistrement des formats dans un fichier à part.
    let registrations = etc.join("lldb_commands");
    if registrations.is_file() {
        commands.push(format!(
            "command source -s 0 \"{}\"",
            registrations.display()
        ));
    }
    commands
}

/// Les binaires que `cargo build` annonce, dans la sortie `--message-format=json`.
fn executables(output: &str) -> Vec<PathBuf> {
    output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|m| m["reason"] == "compiler-artifact")
        .filter(|m| {
            m["target"]["kind"]
                .as_array()
                .is_some_and(|k| k.iter().any(|k| k == "bin"))
        })
        .filter_map(|m| m["executable"].as_str().map(PathBuf::from))
        .collect()
}

const NODE_ADAPTER: &str = include_str!("../assets/node-dap.js");

/// Node et le script de l'adaptateur (écrit dans le dossier privé de Kiln).
pub fn node_adapter() -> Result<(PathBuf, PathBuf), String> {
    let node = crate::lsp::find_program("node").ok_or("node introuvable")?;
    let script = adapter_script("kiln-node-dap.js", NODE_ADAPTER)?;
    Ok((node, script))
}

/// Écrit un adaptateur dans le dossier privé de Kiln, et le réécrit à chaque fois : ce qui sera exécuté est ce que
/// Kiln contient.
fn adapter_script(name: &str, content: &str) -> Result<PathBuf, String> {
    let dir = crate::platform::private_data_dir("adaptateurs")?;
    let mut file = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut file, content.as_bytes()).map_err(|e| e.to_string())?;
    let script = dir.join(name);
    file.persist(&script).map_err(|e| e.to_string())?;
    Ok(script)
}

/// Ce que le débogueur sait lancer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Une application web, dans Chrome.
    Web,
    Node,
    Python,
    Java,
    Go,
}

impl Target {
    pub fn id(self) -> &'static str {
        match self {
            Target::Web => "chrome",
            Target::Node => "node",
            Target::Python => "python",
            Target::Java => "java",
            Target::Go => "go",
        }
    }
}

/// Le dossier d'un programme Go : celui du fichier `.go` ouvert, sinon la racine si elle a un `main.go` ou un `go.mod`.
pub fn go_entry(root: &Path, active: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) =
        active.filter(|p| p.extension().is_some_and(|e| e == "go") && p.starts_with(root))
    {
        return path.parent().map(Path::to_path_buf);
    }
    (root.join("main.go").is_file() || root.join("go.mod").is_file()).then(|| root.to_path_buf())
}

/// Ce qu'on débogue hors Cargo : le fichier ouvert décide (par son extension), sinon ce que le projet sait lancer.
pub fn detect(root: &Path, active: Option<&Path>) -> Option<(Target, PathBuf)> {
    let ext = active
        .filter(|p| p.starts_with(root))
        .and_then(|p| p.extension())
        .map(|e| e.to_string_lossy().into_owned());
    let by_file = match ext.as_deref() {
        Some("py") => python_entry(root, active).map(|p| (Target::Python, p)),
        Some("java") => java_entry(root, active).map(|p| (Target::Java, p)),
        Some("go") => go_entry(root, active).map(|p| (Target::Go, p)),
        Some("js" | "mjs" | "cjs" | "ts" | "mts" | "cts") => {
            node_entry(root, active).map(|p| (Target::Node, p))
        }
        _ => None,
    };
    web_entry(root, active)
        .map(|p| (Target::Web, p))
        .or(by_file)
        .or_else(|| web_entry(root, None).map(|p| (Target::Web, p)))
        .or_else(|| node_entry(root, None).map(|p| (Target::Node, p)))
        .or_else(|| python_entry(root, None).map(|p| (Target::Python, p)))
        .or_else(|| java_entry(root, None).map(|p| (Target::Java, p)))
        .or_else(|| go_entry(root, None).map(|p| (Target::Go, p)))
}

/// Le dossier où lancer le point d'entrée `entry` : son projet (module Go, paquet npm…), qui peut être un sous-dossier
/// de `root`. `go build` refuse de travailler hors du module.
pub fn working_dir(root: &Path, target: Target, entry: &Path) -> PathBuf {
    if target == Target::Web {
        return entry.parent().unwrap_or(root).to_path_buf();
    }
    if target != Target::Go {
        return crate::task::language_project(root, entry);
    }
    // L'entrée Go est le dossier d'un paquet : on cherche son module à partir d'un fichier qu'il contiendrait.
    let inside = if entry.is_dir() {
        entry.join("main.go")
    } else {
        entry.to_path_buf()
    };
    crate::task::project_of(root, Some(&inside), false, |d| d.join("go.mod").is_file())
        .unwrap_or_else(|| root.to_path_buf())
}

/// Le script npm qui sert l'application web de `project` pendant qu'on la développe. `None` si ce n'en est pas une que le
/// débogueur sait suivre : Angular, Vite, et les outils bâtis sur Webpack.
fn web_script(project: &Path) -> Option<&'static str> {
    let package = std::fs::read_to_string(project.join("package.json")).ok()?;
    let package: Value = serde_json::from_str(&package).ok()?;
    let has = |name: &str| {
        ["dependencies", "devDependencies"]
            .iter()
            .any(|kind| package[kind].get(name).is_some())
    };
    // Vite sert aussi à des bibliothèques et à leurs tests : une application a sa page.
    let served = (has("@angular/core") && project.join("angular.json").is_file())
        || (has("vite") && project.join("index.html").is_file())
        || has("react-scripts")
        || has("@vue/cli-service");
    ["dev", "start", "serve"]
        .into_iter()
        .find(|script| served && package["scripts"].get(script).is_some())
}

/// Le `package.json` de l'application web à déboguer : celle dont le fichier ouvert est une source, sinon celle du projet.
/// Un script d'outillage à côté des sources se lance dans Node, et un test n'est pas l'application.
pub fn web_entry(root: &Path, active: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = active {
        let ext = path.extension()?.to_str()?;
        let name = path.file_name()?.to_str()?;
        if !matches!(
            ext,
            "js" | "mjs"
                | "jsx"
                | "ts"
                | "mts"
                | "tsx"
                | "vue"
                | "svelte"
                | "html"
                | "css"
                | "scss"
        ) || name.contains(".spec.")
            || name.contains(".test.")
        {
            return None;
        }
    }
    let project = crate::task::project_of(root, active, false, |d| match active {
        Some(path) if path.starts_with(d) => d.join("package.json").is_file(),
        Some(_) => false,
        None => web_script(d).is_some(),
    })?;
    web_script(&project)?;
    let source = active.is_none_or(|path| {
        path.starts_with(project.join("src")) || path == project.join("index.html")
    });
    source.then(|| project.join("package.json"))
}

/// Chrome, ou un navigateur de la même famille. `RSDEV_CHROME` en impose un.
fn find_browser() -> Option<PathBuf> {
    if let Some(path) = env::var_os("RSDEV_CHROME") {
        return Some(path.into());
    }
    let mut places: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        let folders = [
            Some(PathBuf::from("/Applications")),
            crate::platform::home().map(|h| h.join("Applications")),
        ];
        for name in [
            "Google Chrome",
            "Chromium",
            "Microsoft Edge",
            "Brave Browser",
        ] {
            for folder in folders.iter().flatten() {
                places.push(folder.join(format!("{name}.app/Contents/MacOS/{name}")));
            }
        }
    } else if cfg!(windows) {
        for below in [
            r"Google\Chrome\Application\chrome.exe",
            r"Microsoft\Edge\Application\msedge.exe",
        ] {
            for base in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
                places.extend(env::var_os(base).map(|b| PathBuf::from(b).join(below)));
            }
        }
    }
    places.into_iter().find(|p| p.is_file()).or_else(|| {
        [
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
        ]
        .iter()
        .find_map(|name| crate::lsp::find_program(name))
    })
}

/// La demande de lancement d'une application web : son serveur de développement, puis le navigateur.
pub fn web_launch(project: &Path) -> Result<Value, String> {
    let script = web_script(project).ok_or("aucun script npm ne sert cette application")?;
    let mut request = browser_request(project)?;
    request["script"] = script.into();
    Ok(request)
}

/// Le navigateur pour `project`, avec un profil à lui, loin de celui de tous les jours. Il est gardé d'une fois sur l'autre,
/// pour rester connecté à l'application.
pub(crate) fn browser_request(project: &Path) -> Result<Value, String> {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let browser = find_browser().ok_or("Chrome introuvable (ni Chromium, ni Edge)")?;
    let mut hasher = DefaultHasher::new();
    project.hash(&mut hasher);
    let profile =
        crate::platform::private_data_dir("chrome")?.join(format!("{:x}", hasher.finish()));
    Ok(json!({"browser": browser, "profile": profile, "cwd": project}))
}

const JAVA_ADAPTER: &str = include_str!("../assets/java-dap.py");

/// Python et le script de l'adaptateur Java (qui compile avec `javac -g` et parle JDWP à la JVM).
pub fn java_adapter() -> Result<(PathBuf, PathBuf), String> {
    for tool in ["javac", "java"] {
        crate::lsp::find_program(tool).ok_or(format!("{tool} introuvable"))?;
    }
    let python = crate::lsp::find_program(crate::platform::PYTHON).ok_or("Python introuvable")?;
    let script = adapter_script("kiln-java-dap.py", JAVA_ADAPTER)?;
    Ok((python, script))
}

/// Le programme Java à déboguer : le fichier `.java` ouvert s'il a un `main`, sinon un `Main.java` du projet.
pub fn java_entry(root: &Path, active: Option<&Path>) -> Option<PathBuf> {
    let has_main =
        |p: &Path| std::fs::read_to_string(p).is_ok_and(|t| t.contains("static void main("));
    if let Some(path) =
        active.filter(|p| p.extension().is_some_and(|e| e == "java") && p.starts_with(root))
        && has_main(path)
    {
        return Some(path.to_path_buf());
    }
    [
        "Main.java",
        "src/Main.java",
        "src/main/java/Main.java",
        "App.java",
        "src/main/java/App.java",
    ]
    .iter()
    .map(|name| root.join(name))
    .find(|p| p.is_file() && has_main(p))
}

const PYTHON_ADAPTER: &str = include_str!("../assets/py-dap.py");

/// Python (celui du `.venv` du projet s'il existe) et le script de l'adaptateur.
pub fn python_adapter(root: &Path) -> Result<(PathBuf, PathBuf), String> {
    let venv = root.join(".venv/bin/python3");
    let python = if venv.is_file() {
        venv
    } else {
        crate::lsp::find_program(crate::platform::PYTHON).ok_or("Python introuvable")?
    };
    let script = adapter_script("kiln-py-dap.py", PYTHON_ADAPTER)?;
    Ok((python, script))
}

/// Le programme Python à déboguer : le fichier ouvert, sinon `main.py`, `app.py` ou `__main__.py`.
pub fn python_entry(root: &Path, active: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) =
        active.filter(|p| p.extension().is_some_and(|e| e == "py") && p.starts_with(root))
    {
        return Some(path.to_path_buf());
    }
    ["main.py", "app.py", "__main__.py", "manage.py"]
        .iter()
        .map(|name| root.join(name))
        .find(|p| p.is_file())
}

/// Le programme Node à déboguer : le fichier ouvert s'il est exécutable par Node, sinon le `main` du projet. Dans un projet
/// NestJS, son point d'entrée.
pub fn node_entry(root: &Path, active: Option<&Path>) -> Option<PathBuf> {
    let runnable = |p: &Path| {
        p.extension().is_some_and(|e| {
            ["js", "mjs", "cjs", "ts", "mts", "cts"]
                .iter()
                .any(|x| e == *x)
        })
    };
    if let Some(path) = active.filter(|p| runnable(p) && p.starts_with(root)) {
        // Un contrôleur ou un service de NestJS ne se lance pas seul : c'est l'application qu'on débogue.
        if let Some((entry, sources)) = nest_entry(&crate::task::language_project(root, path))
            && path.starts_with(sources)
            && !std::fs::read_to_string(path).is_ok_and(|t| t.contains("NestFactory."))
        {
            return Some(entry);
        }
        return Some(path.to_path_buf());
    }
    if let Some((entry, _)) = nest_entry(root) {
        return Some(entry);
    }
    let package = std::fs::read_to_string(root.join("package.json")).ok()?;
    let main = serde_json::from_str::<Value>(&package)
        .ok()?
        .get("main")
        .and_then(Value::as_str)
        .unwrap_or("index.js")
        .to_owned();
    Some(root.join(main)).filter(|p| p.is_file())
}

/// L'entrée d'un projet NestJS (`src/main.ts`), d'après son `nest-cli.json`, et le dossier de ses sources.
fn nest_entry(project: &Path) -> Option<(PathBuf, PathBuf)> {
    let text = std::fs::read_to_string(project.join("nest-cli.json")).ok()?;
    let config: Value = serde_json::from_str(&text).ok()?;
    let sources = project.join(config["sourceRoot"].as_str().unwrap_or("src"));
    let entry = sources.join(format!(
        "{}.ts",
        config["entryFile"].as_str().unwrap_or("main")
    ));
    entry.is_file().then_some((entry, sources))
}

/// Ce que Node doit lancer pour `entry`. Un fichier TypeScript d'un projet qui se compile (`tsconfig.json` avec un `outDir`,
/// TypeScript installé) l'est d'abord, par les outils du projet : on rend le JavaScript obtenu, dont la carte de source ramène
/// au `.ts`. Sinon `entry`, que Node lance en retirant ses types. `project` est son paquet npm, dans `root`. Long.
pub fn node_program(root: &Path, project: &Path, entry: &Path) -> Result<PathBuf, String> {
    // Le `tsconfig.json` d'une application web n'est pas fait pour Node.
    if !(entry.extension()).is_some_and(|e| e == "ts" || e == "mts" || e == "cts")
        || web_script(project).is_some()
    {
        return Ok(entry.to_path_buf());
    }
    // Dans un monorepo, les paquets sont souvent installés à la racine.
    let installed = |tool: &str| {
        (project.ancestors().take_while(|d| d.starts_with(root)))
            .map(|d| d.join("node_modules").join(tool))
            .find(|p| p.is_file())
    };
    let config = ["tsconfig.build.json", "tsconfig.json"]
        .iter()
        .map(|name| project.join(name))
        .find(|p| p.is_file());
    let (Some(tsc), Some(config)) = (installed("typescript/bin/tsc"), config) else {
        return Ok(entry.to_path_buf());
    };
    let node = crate::lsp::find_program("node").ok_or("node introuvable")?;
    let run = |tool: &Path, args: &[&str]| -> Result<String, String> {
        let out = crate::platform::command(&node)
            .arg(tool)
            .args(args)
            .current_dir(project)
            .output()
            .map_err(|e| e.to_string())?;
        // `tsc` écrit ses erreurs sur la sortie standard.
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        if out.status.success() {
            Ok(said)
        } else {
            Err(said + &String::from_utf8_lossy(&out.stderr))
        }
    };
    let config = config.to_string_lossy().into_owned();
    let shown: Value = serde_json::from_str(&run(&tsc, &["-p", &config, "--showConfig"])?)
        .map_err(|e| format!("{config} : {e}"))?;
    let options = &shown["compilerOptions"];
    let on = |name: &str| options[name] == true;
    let Some(out_dir) = options["outDir"].as_str() else {
        return Ok(entry.to_path_buf());
    };
    if on("noEmit") || on("emitDeclarationOnly") {
        return Ok(entry.to_path_buf());
    }
    let mapped = on("sourceMap") || on("inlineSourceMap");
    match installed("@nestjs/cli/bin/nest.js").filter(|_| nest_entry(project).is_some()) {
        // Il copie aussi les fichiers joints, et applique ses greffons.
        Some(nest) if mapped => run(&nest, &["build"])?,
        Some(_) => return Err(format!("ajoutez \"sourceMap\": true à {config}")),
        None if mapped => run(&tsc, &["-p", &config])?,
        None => run(&tsc, &["-p", &config, "--sourceMap"])?,
    };
    let out_dir: PathBuf = project.join(out_dir).components().collect();
    let script = compiled(&out_dir, entry).ok_or_else(|| {
        format!(
            "{} n'est pas compilé dans {} : {config} le laisse de côté",
            entry.display(),
            out_dir.display()
        )
    })?;
    // Sans carte, aucun point d'arrêt du `.ts` ne serait atteint.
    if !std::fs::read_to_string(&script).is_ok_and(|t| t.contains("//# sourceMappingURL=")) {
        return Err(format!(
            "{} n'a pas de carte de source. Si le projet passe par Webpack, ajoutez `devtool: 'source-map'` à son \
             webpack.config.js",
            script.display()
        ));
    }
    Ok(script)
}

/// Le JavaScript tiré de `entry` dans `out_dir` : celui dont la carte de source le cite, sinon celui dont le chemin lui
/// ressemble le plus (`dist/outils/a.js` pour `src/outils/a.ts`).
fn compiled(out_dir: &Path, entry: &Path) -> Option<PathBuf> {
    let source = crate::platform::canonical(entry).ok()?;
    let stem = entry.with_extension("");
    let cites = |script: &Path| {
        let map = PathBuf::from(format!("{}.map", script.display()));
        let map: Value = serde_json::from_slice(&std::fs::read(map).ok()?).ok()?;
        let base = (script.parent()?).join(map["sourceRoot"].as_str().unwrap_or_default());
        Some(
            (map["sources"].as_array()?.iter())
                .filter_map(|s| crate::platform::canonical(&base.join(s.as_str()?)).ok())
                .any(|s| s == source),
        )
    };
    let mut best = None;
    let mut folders = vec![out_dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for item in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = item.path();
            if item.file_type().is_ok_and(|t| t.is_dir()) {
                if item.file_name() != "node_modules" {
                    folders.push(path);
                }
                continue;
            }
            let is_script =
                (path.extension()).is_some_and(|e| e == "js" || e == "mjs" || e == "cjs");
            let Some(relative) = (path.strip_prefix(out_dir).ok())
                .filter(|_| is_script)
                .map(|p| p.with_extension(""))
                .filter(|p| stem.ends_with(p))
            else {
                continue;
            };
            let rank = (cites(&path).unwrap_or(false), relative.components().count());
            if best.as_ref().is_none_or(|(found, _)| rank > *found) {
                best = Some((rank, path));
            }
        }
    }
    best.map(|(_, path)| path)
}

/// Compile le projet et rend le binaire à déboguer, ou les erreurs du compilateur.
pub fn build(root: &Path) -> Result<PathBuf, String> {
    let output = crate::platform::command("cargo")
        .current_dir(root)
        .args(["build", "--message-format=json-render-diagnostics"])
        .output()
        .map_err(|e| format!("cargo : {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let mut found = executables(&String::from_utf8_lossy(&output.stdout));
    // Plusieurs binaires : celui qui porte le nom du dossier, sinon le premier.
    let preferred = found
        .iter()
        .position(|p| p.file_name() == root.file_name())
        .unwrap_or(0);
    if found.is_empty() {
        return Err("ce projet ne produit aucun binaire".into());
    }
    Ok(found.swap_remove(preferred))
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{StreamExt as _, executor::block_on};

    #[test]
    fn scripts_are_launched_from_their_own_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("go/cmd/tool")).unwrap();
        std::fs::create_dir_all(root.join("web/src")).unwrap();
        std::fs::write(root.join("go/go.mod"), "module essai").unwrap();
        std::fs::write(root.join("web/package.json"), "{}").unwrap();
        let go = working_dir(root, Target::Go, &root.join("go/cmd/tool"));
        assert_eq!(go, root.join("go"));
        let node = working_dir(root, Target::Node, &root.join("web/src/index.js"));
        assert_eq!(node, root.join("web"));
        let alone = working_dir(root, Target::Python, &root.join("tool.py"));
        assert_eq!(alone, root);
    }

    #[test]
    fn matches_responses_and_reports_events() {
        let mut input = Vec::new();
        for message in [
            json!({"type": "event", "event": "output", "body": {"output": "\u{1b}[32mprêt\u{1b}[39m\n"}}),
            json!({"type": "event", "event": "stopped", "body": {"threadId": 7, "reason": "breakpoint"}}),
            json!({"type": "response", "request_seq": 1, "success": false, "message": "non"}),
        ] {
            write_message(&mut input, &message).unwrap();
        }
        let (reader, mut writer) = io::pipe().unwrap();
        let (session, mut events) = Session::connect(reader, io::sink());
        let answer = session.request("launch", json!({}));
        writer.write_all(&input).unwrap();
        drop(writer);
        assert_eq!(block_on(answer).unwrap(), Err("non".to_owned()));
        assert_eq!(
            block_on(events.next()),
            Some(Event::Output("prêt\n".into()))
        );
        assert_eq!(
            block_on(events.next()),
            Some(Event::Stopped {
                thread: 7,
                reason: "breakpoint".into()
            })
        );
        assert_eq!(block_on(events.next()), Some(Event::Closed));
    }

    #[test]
    fn only_binaries_are_debuggable() {
        let output = concat!(
            r#"{"reason":"compiler-artifact","target":{"kind":["lib"]},"executable":null}"#,
            "\n",
            r#"{"reason":"compiler-artifact","target":{"kind":["bin"]},"executable":"/t/demo"}"#,
        );
        assert_eq!(executables(output), [PathBuf::from("/t/demo")]);
    }

    #[test]
    fn the_open_file_decides_what_is_debugged() {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(dir.path()).unwrap();
        std::fs::write(root.join("package.json"), r#"{"main":"app.js"}"#).unwrap();
        std::fs::write(root.join("app.js"), "").unwrap();
        std::fs::write(root.join("outil.py"), "").unwrap();
        std::fs::write(root.join("main.go"), "package main").unwrap();
        let found = |active: Option<&Path>| detect(&root, active);
        assert_eq!(found(None), Some((Target::Node, root.join("app.js"))));
        let py = root.join("outil.py");
        assert_eq!(found(Some(&py)), Some((Target::Python, py.clone())));
        let go = root.join("main.go");
        assert_eq!(found(Some(&go)), Some((Target::Go, root.clone())));
        assert_eq!(detect(dir.path().join("vide").as_path(), None), None);
    }

    /// Un vrai programme Node sous l'adaptateur : arrêt sur une ligne, pile, variables, pas, fin.
    #[test]
    fn node_programs_stop_on_breakpoints_and_step() {
        let Ok((node, script)) = node_adapter() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(dir.path()).unwrap();
        let program = root.join("essai.js");
        std::fs::write(
            &program,
            "function double(n) {\n  const r = n * 2;\n  return r;\n}\nconst user = { nom: 'Ada', age: 36 };\nconsole.log('début');\nconst total = double(21);\nconsole.log('total', total);\n",
        )
        .unwrap();
        let (session, mut events) = Session::spawn_with(&node, &[&script], &root).unwrap();
        let ask = |command: &str, arguments: Value| {
            block_on(async_timeout(session.request(command, arguments)))
                .unwrap_or_else(|| panic!("{command} sans réponse"))
                .unwrap_or_else(|_| panic!("{command} annulé"))
                .unwrap_or_else(|e| panic!("{command} : {e}"))
        };
        ask("initialize", json!({"adapterID": "node"}));
        let launch = session.request("launch", json!({"program": program, "cwd": root}));
        // L'adaptateur annonce `initialized` une fois attaché à l'inspecteur.
        let mut output = String::new();
        loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Initialized) => break,
                Some(Event::Output(text)) => output.push_str(&text),
                other => panic!("attendu : initialized, reçu {other:?}"),
            }
        }
        let set = ask(
            "setBreakpoints",
            json!({"source": {"path": program}, "breakpoints": [{"line": 2}]}),
        );
        assert_eq!(set["breakpoints"][0]["verified"], true);
        ask("configurationDone", json!({}));
        assert!(block_on(async_timeout(launch)).is_some());
        let stopped = loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Stopped { thread, reason }) => break (thread, reason),
                Some(Event::Output(text)) => output.push_str(&text),
                Some(Event::Continued) => {}
                other => panic!("attendu : stopped, reçu {other:?}"),
            }
        };
        assert_eq!(stopped, (1, "breakpoint".to_owned()));
        let stack = ask("stackTrace", json!({"threadId": 1, "levels": 10}));
        assert_eq!(stack["stackFrames"][0]["name"], "double");
        assert_eq!(stack["stackFrames"][0]["line"], 2);
        assert_eq!(stack["stackFrames"][1]["line"], 7);
        let scopes = ask("scopes", json!({"frameId": 0}));
        let local = scopes["scopes"][0]["variablesReference"].as_i64().unwrap();
        let vars = ask("variables", json!({"variablesReference": local}));
        let names: Vec<&str> = vars["variables"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"n"), "{names:?}");
        assert_eq!(
            ask("evaluate", json!({"expression": "n + 1", "frameId": 0}))["result"],
            "22"
        );
        // Un pas : la ligne suivante.
        ask("next", json!({"threadId": 1}));
        loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Stopped { reason, .. }) => {
                    assert_eq!(reason, "step");
                    break;
                }
                Some(Event::Output(text)) => output.push_str(&text),
                Some(Event::Continued) => {}
                other => panic!("attendu : stopped, reçu {other:?}"),
            }
        }
        let stack = ask("stackTrace", json!({"threadId": 1, "levels": 10}));
        assert_eq!(stack["stackFrames"][0]["line"], 3);
        ask("continue", json!({"threadId": 1}));
        let mut closed = false;
        let mut seen = Vec::new();
        while let Some(event) = block_on(async_timeout(events.next())).flatten() {
            seen.push(format!("{event:?}"));
            match event {
                Event::Output(text) => output.push_str(&text),
                Event::Exited(code) => assert_eq!(code, 0),
                Event::Closed => {
                    closed = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(closed, "la session doit se terminer : {seen:?} {output:?}");
        assert!(
            output.contains("début") && output.contains("total 42"),
            "{output:?}"
        );
    }

    /// Un projet TypeScript qui se compile : son code, et un faux `tsc` qui rend ce que le vrai en tire.
    fn typescript_project(config: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(dir.path()).unwrap();
        for (path, text) in [
            ("package.json", "{}"),
            ("tsconfig.json", config),
            ("src/essai.ts", include_str!("../tests/typescript/essai.ts")),
            (
                "tout/essai.js",
                include_str!("../tests/typescript/essai.js"),
            ),
            (
                "tout/essai.js.map",
                include_str!("../tests/typescript/essai.js.map"),
            ),
            (
                "node_modules/typescript/bin/tsc",
                "const fs = require('fs');\n\
                 if (process.argv.includes('--showConfig')) console.log(fs.readFileSync('tsconfig.json', 'utf8'));\n\
                 else if (fs.existsSync('faute')) { console.log('src/essai.ts(1,1): error'); process.exit(2); }\n\
                 else fs.cpSync('tout', 'dist', { recursive: true });\n",
            ),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        (dir, root)
    }

    #[test]
    fn typescript_is_compiled_only_when_its_project_does() {
        if crate::lsp::find_program("node").is_none() {
            return;
        }
        let (_dir, root) =
            typescript_project(r#"{"compilerOptions":{"outDir":"./dist","sourceMap":true}}"#);
        let entry = root.join("src/essai.ts");
        let program = || node_program(&root, &root, &entry);
        // Un reste d'une ancienne compilation, au chemin plus ressemblant, ne l'emporte pas sur la carte de source.
        std::fs::create_dir_all(root.join("dist/src")).unwrap();
        std::fs::write(root.join("dist/src/essai.js"), "").unwrap();
        assert_eq!(program(), Ok(root.join("dist/essai.js")));
        std::fs::write(root.join("faute"), "").unwrap();
        assert!(program().unwrap_err().contains("error"));
        let script = root.join("dist/essai.js");
        assert_eq!(node_program(&root, &root, &script), Ok(script.clone()));
        std::fs::remove_file(root.join("faute")).unwrap();
        std::fs::write(root.join("tout/essai.js"), "").unwrap();
        assert!(program().unwrap_err().contains("carte de source"));
        // Sans dossier de sortie, Node retire lui-même les types.
        std::fs::write(root.join("tsconfig.json"), r#"{"compilerOptions":{}}"#).unwrap();
        assert_eq!(program(), Ok(entry.clone()));
    }

    #[test]
    fn a_web_source_opens_its_application() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let web = root.join("web");
        std::fs::create_dir_all(web.join("src")).unwrap();
        let package = web.join("package.json");
        let write = |scripts: &str| {
            let text = format!(r#"{{"scripts":{scripts},"devDependencies":{{"vite":"8"}}}}"#);
            std::fs::write(&package, text).unwrap();
        };
        write(r#"{"build":"vite build","start":"vite"}"#);
        let found = |name: &str| web_entry(root, Some(&web.join(name)));
        // Sans page, Vite sert une bibliothèque.
        assert_eq!(found("src/main.ts"), None);
        std::fs::write(web.join("index.html"), "").unwrap();
        for name in [
            "src/main.ts",
            "src/App.vue",
            "src/a/style.css",
            "index.html",
        ] {
            assert_eq!(found(name), Some(package.clone()), "{name}");
        }
        for name in [
            "vite.config.ts",
            "scripts/outil.js",
            "src/a.spec.ts",
            "src/a.py",
        ] {
            assert_eq!(found(name), None, "{name}");
        }
        assert_eq!(web_script(&web), Some("start"));
        assert_eq!(web_entry(root, None), Some(package.clone()));
        assert_eq!(detect(root, None), Some((Target::Web, package.clone())));
        assert_eq!(working_dir(root, Target::Web, &package), web);
        // Un fichier d'un autre dossier n'ouvre pas l'application d'à côté.
        assert_eq!(web_entry(root, Some(&root.join("outil.ts"))), None);
        write(r#"{"build":"vite build"}"#);
        assert_eq!(found("src/main.ts"), None);
    }

    #[test]
    fn a_nest_service_starts_the_application() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let api = root.join("api");
        std::fs::create_dir_all(api.join("src")).unwrap();
        std::fs::write(api.join("package.json"), "{}").unwrap();
        std::fs::write(api.join("nest-cli.json"), r#"{"sourceRoot":"src"}"#).unwrap();
        let file = |name: &str, text: &str| {
            let path = api.join(name);
            std::fs::write(&path, text).unwrap();
            path
        };
        let main = file("src/main.ts", "NestFactory.create(AppModule)");
        let service = file("src/chats.service.ts", "@Injectable()");
        let worker = file("src/worker.ts", "NestFactory.createMicroservice(M)");
        let seed = file("seed.ts", "");
        assert_eq!(node_entry(root, Some(&service)), Some(main.clone()));
        assert_eq!(node_entry(root, Some(&worker)), Some(worker));
        assert_eq!(node_entry(root, Some(&seed)), Some(seed));
        assert_eq!(node_entry(&api, None), Some(main));
    }

    /// Du TypeScript compilé (énumération, propriété de constructeur) : tout se lit dans le `.ts`, jamais dans le `.js`.
    #[test]
    fn compiled_typescript_is_debugged_in_its_source() {
        let Ok((node, script)) = node_adapter() else {
            return;
        };
        let (_dir, root) = typescript_project(r#"{"compilerOptions":{"outDir":"dist"}}"#);
        let source = root.join("src/essai.ts");
        let program = node_program(&root, &root, &source).unwrap();
        let (session, mut events) = Session::spawn_with(&node, &[&script], &root).unwrap();
        let ask = |command: &str, arguments: Value| {
            block_on(async_timeout(session.request(command, arguments)))
                .unwrap_or_else(|| panic!("{command} sans réponse"))
                .unwrap_or_else(|_| panic!("{command} annulé"))
                .unwrap_or_else(|e| panic!("{command} : {e}"))
        };
        let mut until = |wanted: fn(&Event) -> bool| loop {
            let event = block_on(async_timeout(events.next())).flatten();
            let event = event.expect("un événement");
            assert!(wanted(&event) || event != Event::Closed, "fini trop tôt");
            if wanted(&event) {
                break;
            }
        };
        let top = || {
            let stack = ask("stackTrace", json!({"threadId": 1, "levels": 10}));
            let frame = &stack["stackFrames"][0];
            let shown = Path::new(frame["source"]["path"].as_str().unwrap());
            assert_eq!(shown, source);
            (
                frame["name"].as_str().unwrap().to_owned(),
                frame["line"].as_u64().unwrap(),
            )
        };
        let stopped = |event: &Event| matches!(event, Event::Stopped { .. });
        ask("initialize", json!({"adapterID": "node"}));
        let launch = session.request("launch", json!({"program": program, "cwd": root}));
        until(|event| *event == Event::Initialized);
        // La ligne 19 est vide : son point d'arrêt descend à la suivante qui a du code.
        let set = ask(
            "setBreakpoints",
            json!({"source": {"path": source}, "breakpoints": [{"line": 14}, {"line": 19}]}),
        );
        assert_eq!(set["breakpoints"][0]["line"], 14);
        assert_eq!(set["breakpoints"][1]["line"], 20);
        ask("configurationDone", json!({}));
        assert!(block_on(async_timeout(launch)).is_some());
        until(stopped);
        assert_eq!(top(), ("(anonyme)".to_owned(), 20));
        ask("continue", json!({"threadId": 1}));
        until(stopped);
        assert_eq!(top(), ("ajoute".to_owned(), 14));
        let etat = ask(
            "evaluate",
            json!({"expression": "Etat.Ouvert", "frameId": 0}),
        );
        assert_eq!(etat["result"], "\"ouvert\"");
        ask("next", json!({"threadId": 1}));
        until(stopped);
        assert_eq!(top(), ("ajoute".to_owned(), 15));
        ask("stepOut", json!({"threadId": 1}));
        until(stopped);
        // L'appel est fini : la ligne suivante.
        assert_eq!(top().1, 21);
        ask("continue", json!({"threadId": 1}));
        until(|event| *event == Event::Closed);
    }

    /// La tâche d'une configuration finit avant que son programme, qu'elle fabrique ici, soit lancé.
    #[test]
    fn a_configuration_runs_its_task_first() {
        let (Ok((node, script)), Some(_)) = (node_adapter(), crate::lsp::find_program("npm"))
        else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(dir.path()).unwrap();
        std::fs::create_dir(root.join(".vscode")).unwrap();
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
        write(
            "package.json",
            r#"{"scripts":{"build":"node fabrique.js"}}"#,
        );
        write(
            "fabrique.js",
            "require('fs').writeFileSync('fait.js', 'console.log(process.env.SALUT, process.argv[2])')",
        );
        write("casse.js", "process.exit(3)");
        write(
            ".vscode/tasks.json",
            r#"{"tasks": [{"label": "casse", "type": "process", "command": "node", "args": ["casse.js"]}]}"#,
        );
        write(
            ".vscode/launch.json",
            r#"{"configurations": [
                {"name": "va", "type": "node", "request": "launch", "program": "fait.js",
                 "args": ["Mina"], "env": {"SALUT": "Bonjour"}, "preLaunchTask": "npm: build"},
                {"name": "casse", "type": "node", "request": "launch", "program": "fait.js",
                 "preLaunchTask": "casse"}]}"#,
        );
        let open = |name: &str| {
            let (cwd, request) = crate::vscode::launch(&root, name, None).unwrap();
            let (session, events) = Session::spawn_with(&node, &[&script], &cwd).unwrap();
            let answer = session.request("launch", request);
            (session, events, answer)
        };
        let (session, mut events, _answer) = open("va");
        let mut output = String::new();
        loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Initialized) => drop(session.request("configurationDone", json!({}))),
                Some(Event::Output(text)) => output.push_str(&text),
                Some(Event::Exited(code)) => {
                    assert_eq!(code, 0);
                    break;
                }
                other => assert!(
                    matches!(other, Some(Event::Continued)),
                    "{other:?} : {output}"
                ),
            }
        }
        assert!(output.contains("Bonjour Mina"), "{output}");
        let (_session, _events, answer) = open("casse");
        let error = block_on(async_timeout(answer))
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert!(
            error.contains("« casse »") && error.contains('3'),
            "{error}"
        );
    }

    /// Un faux Vitest, qui lance comme le vrai un second processus et y ouvre l'inspecteur au port 9229,
    /// déjà pris ici ou non : l'adaptateur en fait choisir un libre.
    #[test]
    fn a_vitest_test_is_debugged_in_its_own_process() {
        if node_adapter().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(dir.path()).unwrap();
        std::fs::create_dir_all(root.join("node_modules/vitest")).unwrap();
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
        write("package.json", r#"{"devDependencies":{"vitest":"5"}}"#);
        write(
            "node_modules/vitest/vitest.mjs",
            "import { spawn } from 'node:child_process';\n\
             const [, , , file, , title] = process.argv;\n\
             const code = `require('node:inspector').open(9229, '127.0.0.1', true); require('./${file}')`;\n\
             spawn(process.execPath, ['-e', code], { stdio: 'inherit' }).on('close', () => {\n\
               console.log(`bilan de ${title}`);\n\
               process.exit(1);\n\
             });\n",
        );
        let text = "const test = (titre, corps) => corps();\n\
                    test('compte', () => {\n  const total = 1 + 2;\n  console.log(total);\n});\n";
        write("a.test.js", text);
        let path = root.join("a.test.js");
        let _taken = std::net::TcpListener::bind("127.0.0.1:9229");
        let (stops, code, output) = debug_test_file(&root, &path, text, 4, "total");
        assert_eq!((stops, code), (vec![(4, "3".to_owned())], 1), "{output}");
        assert!(output.contains("bilan de compte"), "{output}");
    }

    /// Jest compile en mémoire et nomme ses scripts par leur chemin : un point d'arrêt posé d'après les lignes de la source
    /// tombe d'abord ailleurs, et ne doit pas arrêter le programme.
    #[test]
    fn a_jest_test_stops_only_where_its_source_says() {
        if node_adapter().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(dir.path()).unwrap();
        std::fs::create_dir_all(root.join("node_modules/jest/bin")).unwrap();
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
        write("package.json", r#"{"devDependencies":{"jest":"30"}}"#);
        // La sixième ligne compilée vient de la première de la source, la septième de la sixième.
        write(
            "node_modules/jest/bin/jest.js",
            r#"const filename = require('path').resolve('a.test.ts');
const map = Buffer.from(JSON.stringify({ version: 3, sources: ['a.test.ts'], names: [], mappings: ';;;;;AAAA;AAKA' })).toString('base64');
const code = '\n\n\n\n\nglobalThis.vu = 1;\nglobalThis.vu = 2;\n//# sourceMappingURL=data:application/json;base64,' + map;
require('vm').compileFunction(code, [], { filename })();
"#,
        );
        let text = "globalThis.vu = 1;\n\n\n\n\nglobalThis.vu = 2;\n";
        write("a.test.ts", text);
        let (stops, code, output) =
            debug_test_file(&root, &root.join("a.test.ts"), text, 6, "globalThis.vu");
        assert_eq!((stops, code), (vec![(6, "1".to_owned())], 0), "{output}");
    }

    /// Débogue un fichier de test avec un point d'arrêt : les lignes des arrêts et ce qu'y vaut `expression`, le code de
    /// sortie et ce que l'outil a écrit.
    fn debug_test_file(
        root: &Path,
        path: &Path,
        text: &str,
        line: u64,
        expression: &str,
    ) -> (Vec<(u64, String)>, i64, String) {
        let (node, script) = node_adapter().unwrap();
        let (cwd, request) = crate::testing::debug_request(root, path, text, line as usize - 1)
            .unwrap()
            .unwrap();
        let (session, mut events) = Session::spawn_with(&node, &[&script], &cwd).unwrap();
        let ask = |command: &str, arguments: Value| {
            block_on(async_timeout(session.request(command, arguments)))
                .unwrap()
                .unwrap()
                .unwrap()
        };
        let launch = session.request("launch", request);
        let mut output = String::new();
        let mut stops = Vec::new();
        let code = loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Initialized) => {
                    ask(
                        "setBreakpoints",
                        json!({"source": {"path": path}, "breakpoints": [{"line": line}]}),
                    );
                    ask("configurationDone", json!({}));
                }
                Some(Event::Stopped { .. }) => {
                    let stack = ask("stackTrace", json!({"threadId": 1, "levels": 1}));
                    let value = ask("evaluate", json!({"expression": expression, "frameId": 0}));
                    stops.push((
                        stack["stackFrames"][0]["line"].as_u64().unwrap(),
                        value["result"].as_str().unwrap().to_owned(),
                    ));
                    drop(session.request("continue", json!({"threadId": 1})));
                }
                Some(Event::Output(text)) => output.push_str(&text),
                Some(Event::Exited(code)) => break code,
                Some(Event::Continued) => {}
                other => panic!("{other:?} : {output}"),
            }
        };
        assert!(block_on(async_timeout(launch)).unwrap().unwrap().is_ok());
        (stops, code, output)
    }

    /// Le même programme dans une page, servie par un script npm, dans un Chrome sans fenêtre : arrêt dans le `.ts` au premier
    /// chargement, `this`, retour à la page, et plus de serveur une fois la session fermée.
    #[test]
    fn a_page_is_debugged_in_its_source() {
        debug_page(|root| json!({"script": "dev", "cwd": root}));
    }

    /// Par une configuration de `launch.json`, dont le port n'est plus celui du serveur.
    #[test]
    fn a_page_is_debugged_from_launch_json() {
        debug_page(|root| {
            std::fs::create_dir(root.join(".vscode")).unwrap();
            std::fs::write(
                root.join(".vscode/launch.json"),
                r#"{"configurations": [{"name": "page", "type": "chrome", "request": "launch",
                    "url": "http://127.0.0.1:9/", "preLaunchTask": "npm: dev"}]}"#,
            )
            .unwrap();
            crate::vscode::launch(root, "page", None).unwrap().1
        });
    }

    /// `request` dit comment lancer l'application de `root`.
    fn debug_page(request: impl Fn(&Path) -> Value) {
        let (Ok((node, script)), Some(browser), Some(_)) = (
            node_adapter(),
            find_browser(),
            crate::lsp::find_program("npm"),
        ) else {
            return;
        };
        let (_dir, root) = typescript_project("{}");
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
        write("package.json", r#"{"scripts":{"dev":"node serveur.js"}}"#);
        write(
            "tout/index.html",
            "<!doctype html><title>Essai</title><script src=\"/essai.js\"></script>",
        );
        write(
            "serveur.js",
            "const fs = require('fs');\n\
             const types = { html: 'text/html', js: 'text/javascript', map: 'application/json' };\n\
             const server = require('http').createServer((q, r) => {\n\
               const file = 'tout' + (q.url === '/' ? '/index.html' : q.url);\n\
               if (!fs.existsSync(file)) return r.writeHead(404).end();\n\
               r.writeHead(200, { 'content-type': types[file.split('.').pop()] }).end(fs.readFileSync(file));\n\
             }).listen(0, '127.0.0.1', () => console.log(`Local: http://127.0.0.1:${server.address().port}/`));\n",
        );
        let source = root.join("src").join("essai.ts");
        let profile = tempfile::tempdir().unwrap();
        let (session, mut events) = Session::spawn_with(&node, &[&script], &root).unwrap();
        let ask = |command: &str, arguments: Value| {
            block_on(async_timeout(session.request(command, arguments)))
                .unwrap_or_else(|| panic!("{command} sans réponse"))
                .unwrap_or_else(|_| panic!("{command} annulé"))
                .unwrap_or_else(|e| panic!("{command} : {e}"))
        };
        let mut said = String::new();
        let mut until = |wanted: fn(&Event) -> bool| loop {
            let event = block_on(async_timeout(events.next())).flatten();
            let event = event.unwrap_or_else(|| panic!("rien ne vient : {said}"));
            if let Event::Output(text) = &event {
                said.push_str(text);
            }
            if wanted(&event) {
                break said.clone();
            }
            assert!(event != Event::Closed, "fini trop tôt : {said}");
        };
        ask("initialize", json!({"adapterID": "chrome"}));
        let mut request = request(&root);
        request["browser"] = json!(browser);
        request["profile"] = json!(profile.path());
        request["options"] = json!(["--headless=new"]);
        drop(session.request("launch", request));
        let said = until(|event| *event == Event::Initialized);
        ask(
            "setBreakpoints",
            json!({"source": {"path": source}, "breakpoints": [{"line": 14}]}),
        );
        ask("configurationDone", json!({}));
        until(|event| matches!(event, Event::Stopped { .. }));
        let stack = ask("stackTrace", json!({"threadId": 1, "levels": 10}));
        let lines: Vec<_> = (stack["stackFrames"].as_array().unwrap().iter())
            .map(|f| (f["source"]["path"].as_str().unwrap(), f["line"].as_u64()))
            .collect();
        let path = source.to_str().unwrap();
        assert_eq!(lines, [(path, Some(14)), (path, Some(20))]);
        let scopes = ask("scopes", json!({"frameId": 0}));
        let local = &scopes["scopes"][0]["variablesReference"];
        let variables = ask("variables", json!({"variablesReference": local}));
        assert_eq!(variables["variables"][0]["name"], "this");
        assert_eq!(variables["variables"][0]["value"], "Refuge");
        ask("continue", json!({"threadId": 1}));
        // La console de la page arrive dans le panneau.
        until(|event| matches!(event, Event::Output(text) if text == "Mina ouvert\n"));
        let title = ask("evaluate", json!({"expression": "document.title"}));
        assert_eq!(title["result"], "\"Essai\"");
        let address = said.split("http://").nth(1).unwrap();
        let address = address.split('/').next().unwrap().to_owned();
        assert!(std::net::TcpStream::connect(&address).is_ok());
        drop(session);
        for _ in 0..100 {
            if std::net::TcpStream::connect(&address).is_err() {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("le serveur tourne encore");
    }

    /// Fermer la session arrête aussi le programme : un serveur garderait son port.
    #[cfg(unix)]
    #[test]
    fn the_program_stops_with_its_session() {
        let Ok((node, script)) = node_adapter() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(dir.path()).unwrap();
        let program = root.join("serveur.js");
        std::fs::write(
            &program,
            "console.log('pid ' + process.pid);\nsetInterval(() => {}, 1000);\n",
        )
        .unwrap();
        let (session, mut events) = Session::spawn_with(&node, &[&script], &root).unwrap();
        drop(session.request("launch", json!({"program": program, "cwd": root})));
        let pid = loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Initialized) => {
                    drop(session.request("configurationDone", json!({})));
                }
                Some(Event::Output(text)) => {
                    if let Some(pid) = text.trim().strip_prefix("pid ") {
                        break pid.to_owned();
                    }
                }
                Some(_) => {}
                None => panic!("le programme n'a pas démarré"),
            }
        };
        drop(session);
        let alive = || {
            crate::platform::command("kill")
                .args(["-0", &pid])
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        for _ in 0..100 {
            if !alive() {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("le programme tourne encore");
    }

    /// Un vrai programme Java sous l'adaptateur (`javac` + JDWP) : arrêt sur une ligne, pile, variables, pas, fin.
    #[test]
    fn java_programs_stop_on_breakpoints_and_step() {
        let Ok((python, script)) = java_adapter() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(dir.path()).unwrap();
        let program = root.join("Main.java");
        std::fs::write(
            &program,
            "public class Main {\n    static int twice(int n) {\n        int r = n * 2;\n        return r;\n    }\n\n    public static void main(String[] args) {\n        String nom = \"Ada\";\n        System.out.println(\"début\");\n        int total = twice(21);\n        System.out.println(\"total \" + total);\n    }\n}\n",
        )
        .unwrap();
        let (session, mut events) = Session::spawn_with(&python, &[&script], &root).unwrap();
        let ask = |command: &str, arguments: Value| {
            block_on(async_timeout(session.request(command, arguments)))
                .unwrap_or_else(|| panic!("{command} sans réponse"))
                .unwrap_or_else(|_| panic!("{command} annulé"))
                .unwrap_or_else(|e| panic!("{command} : {e}"))
        };
        ask("initialize", json!({"adapterID": "java"}));
        let launch = session.request("launch", json!({"program": program, "cwd": root}));
        let mut output = String::new();
        loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Initialized) => break,
                Some(Event::Output(text)) => output.push_str(&text),
                other => panic!("attendu : initialized, reçu {other:?} {output:?}"),
            }
        }
        assert!(block_on(async_timeout(launch)).is_some());
        let set = ask(
            "setBreakpoints",
            json!({"source": {"path": program}, "breakpoints": [{"line": 3}]}),
        );
        assert_eq!(set["breakpoints"][0]["verified"], true);
        ask("configurationDone", json!({}));
        let stopped = loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Stopped { thread, reason }) => break (thread, reason),
                Some(Event::Output(text)) => output.push_str(&text),
                Some(Event::Continued) => {}
                other => panic!("attendu : stopped, reçu {other:?} {output:?}"),
            }
        };
        assert_eq!(stopped, (1, "breakpoint".to_owned()));
        let stack = ask("stackTrace", json!({"threadId": 1, "levels": 10}));
        assert_eq!(stack["stackFrames"][0]["name"], "Main.twice");
        assert_eq!(stack["stackFrames"][0]["line"], 3);
        assert_eq!(stack["stackFrames"][1]["name"], "Main.main");
        assert_eq!(stack["stackFrames"][1]["line"], 10);
        let scopes = ask("scopes", json!({"frameId": 0}));
        let local = scopes["scopes"][0]["variablesReference"].as_i64().unwrap();
        let vars = ask("variables", json!({"variablesReference": local}));
        assert_eq!(vars["variables"][0]["name"], "n");
        assert_eq!(vars["variables"][0]["value"], "21");
        // Dans `main` : une chaîne.
        let scopes = ask("scopes", json!({"frameId": 1}));
        let local = scopes["scopes"][0]["variablesReference"].as_i64().unwrap();
        let vars = ask("variables", json!({"variablesReference": local}));
        let nom = vars["variables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == "nom")
            .unwrap_or_else(|| panic!("{vars}"));
        assert_eq!(nom["value"], "\"Ada\"");
        ask("next", json!({"threadId": 1}));
        loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Stopped { reason, .. }) => {
                    assert_eq!(reason, "step");
                    break;
                }
                Some(Event::Output(text)) => output.push_str(&text),
                Some(Event::Continued) => {}
                other => panic!("attendu : stopped, reçu {other:?}"),
            }
        }
        let stack = ask("stackTrace", json!({"threadId": 1, "levels": 10}));
        assert_eq!(stack["stackFrames"][0]["line"], 4);
        ask("continue", json!({"threadId": 1}));
        let mut closed = false;
        while let Some(event) = block_on(async_timeout(events.next())).flatten() {
            match event {
                Event::Output(text) => output.push_str(&text),
                Event::Exited(code) => assert_eq!(code, 0),
                Event::Closed => {
                    closed = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(closed, "la session doit se terminer : {output:?}");
        assert!(
            output.contains("début") && output.contains("total 42"),
            "{output:?}"
        );
    }

    /// Un vrai programme Go sous Delve : arrêt sur une ligne, pile, variables, pas, fin.
    #[test]
    fn go_programs_stop_on_breakpoints_and_step() {
        // Sous un service (le runner de la CI), macOS refuse à Delve le contrôle du programme (`task_for_pid`).
        if std::env::var_os("KILN_SANS_DEBOGAGE").is_some() {
            eprintln!("débogage Go non essayé : KILN_SANS_DEBOGAGE");
            return;
        }
        let (Some(dlv), Some(_)) = (
            crate::lsp::find_program("dlv"),
            crate::lsp::find_program("go"),
        ) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(dir.path()).unwrap();
        std::fs::write(root.join("go.mod"), "module essai\n\ngo 1.21\n").unwrap();
        let program = root.join("main.go");
        std::fs::write(
            &program,
            "package main\n\nimport \"fmt\"\n\nfunc double(n int) int {\n\tr := n * 2\n\treturn r\n}\n\nfunc main() {\n\tfmt.Println(\"début\")\n\ttotal := double(21)\n\tfmt.Println(\"total\", total)\n}\n",
        )
        .unwrap();
        let (session, mut events) = Session::spawn_dlv(&dlv, &root).unwrap();
        let ask = |command: &str, arguments: Value| {
            block_on(async_timeout(session.request(command, arguments)))
                .unwrap_or_else(|| panic!("{command} sans réponse"))
                .unwrap_or_else(|_| panic!("{command} annulé"))
                .unwrap_or_else(|e| panic!("{command} : {e}"))
        };
        ask(
            "initialize",
            json!({"adapterID": "go", "linesStartAt1": true, "columnsStartAt1": true, "pathFormat": "path"}),
        );
        let launch = session.request(
            "launch",
            json!({"mode": "debug", "program": root, "cwd": root}),
        );
        let mut output = String::new();
        loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Initialized) => break,
                Some(Event::Output(text)) => output.push_str(&text),
                other => panic!("attendu : initialized, reçu {other:?} {output:?}"),
            }
        }
        let set = ask(
            "setBreakpoints",
            json!({"source": {"path": program}, "breakpoints": [{"line": 6}]}),
        );
        assert_eq!(set["breakpoints"][0]["verified"], true, "{set}");
        ask("configurationDone", json!({}));
        let _ = block_on(async_timeout(launch));
        let thread = loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Stopped { thread, reason }) => {
                    assert_eq!(reason, "breakpoint");
                    break thread;
                }
                Some(Event::Output(text)) => output.push_str(&text),
                Some(Event::Continued) => {}
                other => panic!("attendu : stopped, reçu {other:?} {output:?}"),
            }
        };
        let stack = ask("stackTrace", json!({"threadId": thread, "levels": 10}));
        assert_eq!(stack["stackFrames"][0]["name"], "main.double", "{stack}");
        assert_eq!(stack["stackFrames"][0]["line"], 6);
        let frame = stack["stackFrames"][0]["id"].clone();
        let scopes = ask("scopes", json!({"frameId": frame}));
        let local = scopes["scopes"][0]["variablesReference"].as_i64().unwrap();
        let vars = ask("variables", json!({"variablesReference": local}));
        let n = vars["variables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == "n")
            .unwrap_or_else(|| panic!("{vars}"));
        assert_eq!(n["value"], "21");
        ask("next", json!({"threadId": thread}));
        loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Stopped { .. }) => break,
                Some(Event::Output(text)) => output.push_str(&text),
                Some(Event::Continued) => {}
                other => panic!("attendu : stopped, reçu {other:?}"),
            }
        }
        let stack = ask("stackTrace", json!({"threadId": thread, "levels": 10}));
        assert_eq!(stack["stackFrames"][0]["line"], 7);
        ask("continue", json!({"threadId": thread}));
        let mut closed = false;
        while let Some(event) = block_on(async_timeout(events.next())).flatten() {
            match event {
                Event::Output(text) => output.push_str(&text),
                Event::Closed => {
                    closed = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(closed, "la session doit se terminer : {output:?}");
        assert!(
            output.contains("début") && output.contains("total 42"),
            "{output:?}"
        );
    }

    /// Un vrai programme Python sous l'adaptateur : arrêt sur une ligne, pile, variables, pas, fin.
    #[test]
    fn python_programs_stop_on_breakpoints_and_step() {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(dir.path()).unwrap();
        let Ok((python, script)) = python_adapter(&root) else {
            return;
        };
        let program = root.join("essai.py");
        std::fs::write(
            &program,
            "def double(n):\n    r = n * 2\n    return r\n\nuser = {'nom': 'Ada', 'age': 36}\nprint('début')\ntotal = double(21)\nprint('total', total)\n",
        )
        .unwrap();
        let (session, mut events) = Session::spawn_with(&python, &[&script], &root).unwrap();
        let ask = |command: &str, arguments: Value| {
            block_on(async_timeout(session.request(command, arguments)))
                .unwrap_or_else(|| panic!("{command} sans réponse"))
                .unwrap_or_else(|_| panic!("{command} annulé"))
                .unwrap_or_else(|e| panic!("{command} : {e}"))
        };
        ask("initialize", json!({"adapterID": "python"}));
        let launch = session.request("launch", json!({"program": program, "cwd": root}));
        let mut output = String::new();
        loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Initialized) => break,
                Some(Event::Output(text)) => output.push_str(&text),
                other => panic!("attendu : initialized, reçu {other:?}"),
            }
        }
        let set = ask(
            "setBreakpoints",
            json!({"source": {"path": program}, "breakpoints": [{"line": 2}]}),
        );
        assert_eq!(set["breakpoints"][0]["verified"], true);
        ask("configurationDone", json!({}));
        assert!(block_on(async_timeout(launch)).is_some());
        let stopped = loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Stopped { thread, reason }) => break (thread, reason),
                Some(Event::Output(text)) => output.push_str(&text),
                Some(Event::Continued) => {}
                other => panic!("attendu : stopped, reçu {other:?}"),
            }
        };
        assert_eq!(stopped, (1, "breakpoint".to_owned()));
        let stack = ask("stackTrace", json!({"threadId": 1, "levels": 10}));
        assert_eq!(stack["stackFrames"][0]["name"], "double");
        assert_eq!(stack["stackFrames"][0]["line"], 2);
        assert_eq!(stack["stackFrames"][1]["line"], 7);
        let scopes = ask("scopes", json!({"frameId": 0}));
        let local = scopes["scopes"][0]["variablesReference"].as_i64().unwrap();
        let vars = ask("variables", json!({"variablesReference": local}));
        assert_eq!(vars["variables"][0]["name"], "n");
        assert_eq!(vars["variables"][0]["value"], "21");
        assert_eq!(
            ask("evaluate", json!({"expression": "n + 1", "frameId": 0}))["result"],
            "22"
        );
        ask("next", json!({"threadId": 1}));
        loop {
            match block_on(async_timeout(events.next())).flatten() {
                Some(Event::Stopped { reason, .. }) => {
                    assert_eq!(reason, "step");
                    break;
                }
                Some(Event::Output(text)) => output.push_str(&text),
                other => panic!("attendu : stopped, reçu {other:?}"),
            }
        }
        let stack = ask("stackTrace", json!({"threadId": 1, "levels": 10}));
        assert_eq!(stack["stackFrames"][0]["line"], 3);
        ask("continue", json!({"threadId": 1}));
        let mut closed = false;
        while let Some(event) = block_on(async_timeout(events.next())).flatten() {
            match event {
                Event::Output(text) => output.push_str(&text),
                Event::Exited(code) => assert_eq!(code, 0),
                Event::Closed => {
                    closed = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(closed, "la session doit se terminer : {output:?}");
        assert!(
            output.contains("début") && output.contains("total 42"),
            "{output:?}"
        );
    }

    /// Une attente bornée : un adaptateur muet fait échouer le test au lieu de le bloquer. Large, car Delve compile le
    /// programme avant de répondre : la première fois, cache de Go vide, cela dépasse 20 s sous Windows.
    async fn async_timeout<T>(future: impl std::future::Future<Output = T>) -> Option<T> {
        use futures::FutureExt as _;
        let timer = futures::future::poll_fn({
            let start = std::time::Instant::now();
            move |cx| {
                if start.elapsed() > std::time::Duration::from_secs(120) {
                    std::task::Poll::Ready(())
                } else {
                    cx.waker().wake_by_ref();
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    std::task::Poll::Pending
                }
            }
        });
        futures::select! {
            value = Box::pin(future).fuse() => Some(value),
            () = timer.fuse() => None,
        }
    }
}
