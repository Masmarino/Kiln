//! L'atelier : confier une tâche à un agent (Claude Code, Codex…) dans une copie du projet, puis relire ce qu'il a fait.
//!
//! L'agent se pilote par ACP (Agent Client Protocol). Il travaille dans un clone **indépendant** : un arbre de travail lié
//! partagerait `.git` (branches, crochets, configuration), et un clone local ordinaire partage par des liens physiques les
//! fichiers d'objets, qu'un agent pourrait donc abîmer. Rien ne revient dans le projet sans l'utilisateur.
//!
//! L'agent et ses commandes sont enfermés (voir [`enclos`]). Kiln suit la copie depuis un dépôt à part, que l'agent ne voit
//! pas : lancer Git dans la copie obéirait à une configuration qu'il a pu écrire, donc hors de l'enclos.

mod claude;
mod codex;
pub mod controles;
mod depart;
pub mod echecs;
pub mod enclos;
pub mod outils;
pub mod passerelle;
pub mod relecture;
pub mod taches;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

use agent_client_protocol::{
    AcpAgent, AcpAgentConfig, Client,
    schema::ProtocolVersion,
    v1::schema::{
        AuthenticateRequest, CancelNotification, ContentBlock, ErrorCode, InitializeRequest,
        NewSessionRequest, PermissionOptionKind, PromptRequest, RequestPermissionOutcome,
        RequestPermissionRequest, RequestPermissionResponse, ResumeSessionRequest,
        SelectedPermissionOutcome, SessionNotification, SessionUpdate, SetSessionModeRequest,
        SetSessionTitleRequest, StopReason, TextContent,
    },
};
use futures::future::BoxFuture;
use passerelle::Gateway;

/// Le programme qui parle ACP, et ce qu'on ajoute à son environnement.
#[derive(Debug, Clone, Default)]
pub struct Agent {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// Les dossiers de son programme, qu'il doit pouvoir lire.
    pub read: Vec<PathBuf>,
    /// Les adresses de son fournisseur, en plus des dépôts de paquets.
    pub hosts: Vec<String>,
    /// Le mode, parmi les siens, où il demande avant d'agir. Il est imposé : un agent qui le refuse ne travaille pas.
    pub mode: String,
    /// Ses réglages, passés à l'ouverture d'une session.
    pub meta: Option<Meta>,
    /// De quoi le connecter, s'il ne trouve pas son jeton dans son environnement.
    pub login: Option<Login>,
    /// La variable qui lui dit où ranger ses fichiers passagers, s'il ne suit pas celle du système.
    pub temp: Option<&'static str>,
}

type Meta = serde_json::Map<String, serde_json::Value>;

/// Une connexion par le protocole : rien n'en passe par l'environnement, que ses commandes liraient.
#[derive(Clone)]
pub struct Login {
    pub method: String,
    pub meta: Option<Meta>,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Login({})", self.method)
    }
}

/// Une demande d'accord de l'agent, avant d'agir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub title: String,
    /// Ce que l'agent veut faire, tel que le protocole le classe (`edit`, `execute`, `fetch`…).
    pub kind: String,
    /// La demande vient de Kiln, pas de l'agent : `title` est une adresse qu'un programme veut joindre.
    pub network: bool,
}

impl Request {
    pub fn network(host: String) -> Self {
        Self {
            title: host,
            kind: String::new(),
            network: true,
        }
    }
}

/// Ce qu'on demande à l'agent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Order {
    pub text: String,
    /// La session à reprendre : il se souvient alors de ce qu'il a fait.
    pub session: Option<String>,
    /// Ce qu'il faut lui rappeler si elle ne peut pas être reprise.
    pub reminder: String,
}

/// Ce que l'agent raconte en travaillant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Le nom de sa session, pour la reprendre plus tard.
    Session(String),
    Text(String),
    Tool {
        title: String,
        status: String,
    },
    Asked {
        request: Request,
        allowed: bool,
    },
    /// Une adresse que l'agent, ou un programme qu'il a lancé, a voulu joindre, et que Kiln refuse sans rien demander.
    Refused(String),
}

/// Comment la tâche s'est finie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Done,
    Cancelled,
    /// L'agent a refusé, ou s'est arrêté à une limite.
    Stopped,
}

/// Une copie de travail : l'état du projet au départ, travail non validé compris, et les dossiers de l'agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workcopy {
    /// Le dossier de la tâche, qui contient tout le reste.
    place: PathBuf,
    /// La copie du projet, où travaille l'agent.
    pub dir: PathBuf,
}

fn git(dir: &Path, args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>, String> {
    use std::io::Write as _;
    // `trust::git` ne se place pas dans `dir` : sans ceci, Git agirait sur le dossier courant de Kiln.
    let mut child = crate::trust::git(dir)
        .current_dir(dir)
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin.write_all(input).map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

const AUTHOR: [&str; 6] = [
    "-c",
    "user.name=Kiln",
    "-c",
    "user.email=kiln@localhost",
    "-c",
    "commit.gpgSign=false",
];
const FIRST: [&str; 5] = [
    "commit",
    "--quiet",
    "--allow-empty",
    "--no-verify",
    "--message=Départ de la tâche",
];

/// Copie un fichier du projet. Un lien n'est refait que s'il est suivi par Git : un autre pourrait mener n'importe où.
fn copy(from: &Path, to: &Path, tracked: bool) -> std::io::Result<()> {
    // Absent : supprimé depuis le dernier commit.
    let Ok(meta) = from.symlink_metadata() else {
        return Ok(());
    };
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if meta.is_file() {
        fs::copy(from, to)?;
    } else if meta.is_symlink() && tracked {
        #[cfg(unix)]
        std::os::unix::fs::symlink(fs::read_link(from)?, to)?;
    }
    Ok(())
}

impl Workcopy {
    /// Une copie déjà faite.
    pub fn open(place: &Path) -> Option<Self> {
        let place = crate::platform::canonical(place).ok()?;
        let copy = Self {
            dir: place.join("copie"),
            place,
        };
        copy.place.join("suivi.git").is_dir().then_some(copy)
    }

    /// Copie le projet `root` dans `place`, qui ne doit pas exister.
    pub fn create(root: &Path, place: &Path) -> Result<Self, String> {
        Self::make(root, place, None)
    }

    /// Copie dans `place` le code de `commit`, que le dépôt du projet contient. Le travail en cours n'y entre pas.
    pub fn create_at(root: &Path, place: &Path, commit: &str) -> Result<Self, String> {
        Self::make(root, place, Some(commit))
    }

    fn make(root: &Path, place: &Path, commit: Option<&str>) -> Result<Self, String> {
        if place.symlink_metadata().is_ok() {
            return Err(format!("{} existe déjà", place.display()));
        }
        fs::create_dir_all(place).map_err(|e| e.to_string())?;
        // Sans lien : l'enclos compare des chemins réels.
        let place = crate::platform::canonical(place).map_err(|e| e.to_string())?;
        let copy = Self {
            dir: place.join("copie"),
            place,
        };
        match copy.fill(root, commit) {
            Ok(()) => Ok(copy),
            Err(error) => {
                fs::remove_dir_all(&copy.place).ok();
                Err(error)
            }
        }
    }

    /// Les fichiers de ce commit, tels que Git les écrirait ici. Ni crochet, ni sous-module, ni téléchargement.
    fn check_out(&self, root: &Path, commit: &str) -> Result<(), String> {
        let known = format!("{commit}^{{commit}}");
        if git(&self.dir, &["cat-file", "-e", &known], None).is_err() {
            // Un dépôt incomplet n'est pas recopié en entier : il manque ce qui n'a pas de nom.
            let args = [
                "fetch",
                "--quiet",
                "--no-tags",
                "--update-shallow",
                "--upload-pack=git -c uploadpack.allowAnySHA1InWant=true upload-pack",
                "--",
                &root.to_string_lossy(),
                commit,
            ];
            git(&self.dir, &args, None)?;
        }
        // Les fins de ligne du projet, qui a pu les régler pour lui seul : sinon le commit changerait toutes les lignes.
        for key in ["core.autocrlf", "core.eol"] {
            if let Ok(value) = git(root, &["config", "--get", key], None) {
                let value = String::from_utf8_lossy(&value);
                git(&self.dir, &["config", key, value.trim()], None)?;
            }
        }
        // Les fichiers gérés par Git LFS restent des renvois : l'agent n'a pas accès au dépôt distant.
        let args = [
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "filter.lfs.smudge=",
            "-c",
            "filter.lfs.process=",
            "-c",
            "filter.lfs.required=false",
            "checkout",
            "--quiet",
            "--force",
            "--detach",
            commit,
        ];
        git(&self.dir, &args, None).map(drop)
    }

    fn fill(&self, root: &Path, commit: Option<&str>) -> Result<(), String> {
        let (from, to) = (root.to_string_lossy(), self.dir.to_string_lossy());
        // `--no-hardlinks` : les objets sont recopiés, pas partagés.
        git(
            root,
            &[
                "clone",
                "--quiet",
                "--no-hardlinks",
                "--no-checkout",
                "--",
                &from,
                &to,
            ],
            None,
        )?;
        // Sans dépôt d'origine, un `git push` de l'agent n'atteint pas le projet.
        git(&self.dir, &["remote", "remove", "origin"], None)?;
        // Le dossier d'où viennent les fichiers : le projet, ou la copie elle-même quand Git les y a écrits.
        let origin = if let Some(commit) = commit {
            self.check_out(root, commit)?;
            &self.dir
        } else {
            root
        };
        let list = |args: &[&str]| {
            let out = git(origin, &[&["ls-files", "-z"], args].concat(), None)?;
            let names = String::from_utf8_lossy(&out).into_owned();
            let names = names.split('\0').filter(|n| !n.is_empty());
            Ok::<_, String>(names.map(str::to_owned).collect::<Vec<_>>())
        };
        // Les fichiers tels qu'ils sont, et non tirés de Git : il convertit les fins de ligne et passe des filtres, et la
        // reprise verrait alors des désaccords partout.
        let files = if commit.is_some() {
            Vec::new()
        } else {
            vec![
                (list(&["--cached"])?, true),
                (list(&["--others", "--exclude-standard"])?, false),
            ]
        };
        // Avant les commits de la copie, qui changent son index.
        let forced = list(&["--cached", "--ignored", "--exclude-standard"])?;
        for (names, tracked) in files {
            for name in names {
                copy(&root.join(&name), &self.dir.join(&name), tracked)
                    .map_err(|e| format!("{name} : {e}"))?;
            }
        }
        // Le point de départ, deux fois : dans la copie pour l'agent, dans le suivi pour Kiln.
        git(&self.dir, &["reset", "--quiet"], None)?;
        git(&self.dir, &["add", "--all"], None)?;
        git(&self.dir, &[&AUTHOR[..], &FIRST[..]].concat(), None)?;
        for name in ["maison", "temp"] {
            fs::create_dir(self.place.join(name)).map_err(|e| e.to_string())?;
        }
        self.track(&["init", "--quiet"])?;
        let info = self.place.join("suivi.git").join("info");
        fs::create_dir_all(&info)
            .and_then(|()| fs::write(info.join("attributes"), relecture::ATTRIBUTES))
            .map_err(|e| e.to_string())?;
        self.track(&["add", "--all"])?;
        // Suivis par le projet bien qu'ignorés : `add` les passerait, et leurs changements ne se verraient pas.
        let forced: Vec<String> = (forced.into_iter())
            .filter(|name| self.dir.join(name).symlink_metadata().is_ok())
            .collect();
        if !forced.is_empty() {
            let args = [
                "add",
                "--force",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ];
            let args = [&["--literal-pathspecs"], &args[..]].concat();
            self.track_with(&args, Some(forced.join("\0").into_bytes()), None)?;
        }
        self.track(&[&AUTHOR[..], &FIRST[..]].concat())?;
        Ok(())
    }

    /// Met à jour l'index du suivi. Le panneau et la relecture le lisent en même temps, et Git échoue au lieu d'attendre :
    /// chacun son tour, jusqu'à ce que la garde rendue soit lâchée.
    fn stage(&self, args: &[&str]) -> Result<std::sync::MutexGuard<'static, ()>, String> {
        static TURN: Mutex<()> = Mutex::new(());
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        // Kiln coupé en plein travail laisse ce verrou, qui bloquerait la tâche pour toujours.
        let lock = self.place.join("suivi.git").join("index.lock");
        let old = (lock.metadata().and_then(|m| m.modified()).ok())
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(120));
        if old {
            fs::remove_file(&lock).ok();
        }
        self.track(args)?;
        Ok(turn)
    }

    /// Git sur les fichiers de la copie, mais avec le dépôt et la configuration de Kiln.
    fn track(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        self.track_with(args, None, None)
    }

    /// Comme [`Self::track`], avec de quoi lire et un autre index.
    fn track_with(
        &self,
        args: &[&str],
        input: Option<Vec<u8>>,
        index: Option<&Path>,
    ) -> Result<Vec<u8>, String> {
        use std::io::Write as _;
        let mut command = crate::platform::command("git");
        if let Some(index) = index {
            command.env("GIT_INDEX_FILE", index);
        }
        let mut child = command
            .arg("--git-dir")
            .arg(self.place.join("suivi.git"))
            .arg("--work-tree")
            .arg(&self.dir)
            .args(args)
            .current_dir(&self.dir)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        // Sur un autre fil : Git peut répondre avant d'avoir tout lu, et les deux s'attendraient.
        if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
            std::thread::spawn(move || stdin.write_all(&input).ok());
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
        }
    }

    /// Tout ce que l'agent a changé depuis le départ, commits et fichiers nouveaux compris.
    pub fn diff(&self) -> Result<String, String> {
        let _index = self.stage(&["add", "--all", "--intent-to-add"])?;
        self.track(&["diff", "--no-ext-diff", "--no-textconv", "HEAD"])
            .map(|d| String::from_utf8_lossy(&d).into_owned())
    }

    /// Les fichiers changés, avec leurs lignes ajoutées et retirées (aucune pour un fichier binaire).
    pub fn summary(&self) -> Result<Vec<(String, usize, usize)>, String> {
        let _index = self.stage(&["add", "--all", "--intent-to-add"])?;
        let out = self.track(&["diff", "--numstat", "--no-renames", "-z", "HEAD"])?;
        Ok(String::from_utf8_lossy(&out)
            .split('\0')
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                let mut count = || parts.next().map(|n| n.parse().unwrap_or(0));
                let (added, removed) = (count()?, count()?);
                Some((parts.next()?.to_owned(), added, removed))
            })
            .collect())
    }

    /// Ce que l'agent peut toucher. `read` : ce qu'il peut lire en plus, dont son propre programme.
    pub fn enclosure(&self, read: Vec<PathBuf>) -> enclos::Enclosure {
        enclos::Enclosure {
            copy: self.dir.clone(),
            home: self.place.join("maison"),
            temp: self.place.join("temp"),
            read,
            door: None,
        }
    }

    pub fn remove(self) -> Result<(), String> {
        fs::remove_dir_all(&self.place).map_err(|e| e.to_string())
    }
}

/// La réponse du protocole : une seule fois, jamais « toujours ». Sans option à usage unique, c'est non.
fn answer(request: &RequestPermissionRequest, allowed: bool) -> RequestPermissionResponse {
    let wanted = if allowed {
        PermissionOptionKind::AllowOnce
    } else {
        PermissionOptionKind::RejectOnce
    };
    let outcome = request
        .options
        .iter()
        .find(|o| o.kind == wanted)
        .map_or(RequestPermissionOutcome::Cancelled, |o| {
            RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(o.option_id.clone()))
        });
    RequestPermissionResponse::new(outcome)
}

/// Le titre d'une demande, avec les fichiers visés qu'il ne nomme pas : Codex écrit seulement « Edit files ».
fn named_files<'a>(title: &str, paths: impl Iterator<Item = &'a Path>, copy: &Path) -> String {
    let mut said = title.to_owned();
    for path in paths {
        let shown = path.strip_prefix(copy).unwrap_or(path).to_string_lossy();
        // En entier, et reconnaissable : dans « Edit files », un fichier nommé « files » passerait inaperçu.
        let named = |word: &str| word.trim_matches(['`', '"', '\'']) == shown;
        if !shown.contains(['.', '/', '\\']) || !title.split_whitespace().any(named) {
            said.push('\n');
            said.push_str(&shown);
        }
    }
    said
}

fn label<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Confie `order` à l'agent dans `copy`. `decide` répond à ses demandes, `tell` reçoit ce qu'il raconte, et `stop` l'arrête
/// dès qu'il se termine.
pub async fn run(
    agent: Agent,
    copy: &Workcopy,
    order: Order,
    decide: impl Fn(Request) -> BoxFuture<'static, bool> + Send + Sync + 'static,
    tell: impl Fn(Event) + Send + Sync + Clone + 'static,
    stop: impl Future<Output = ()> + Send,
) -> Result<End, String> {
    let decide = Arc::new(decide);
    let (ask, heard, refused) = (decide.clone(), tell.clone(), tell.clone());
    let gateway = Gateway::open(
        &agent.hosts,
        move |host| {
            let request = Request::network(host);
            let (answered, heard) = (ask(request.clone()), heard.clone());
            Box::pin(async move {
                let allowed = answered.await;
                heard(Event::Asked { request, allowed });
                allowed
            })
        },
        move |host| refused(Event::Refused(host)),
    )?;
    let mut enclosure = copy.enclosure(agent.read);
    enclosure.door = Some(gateway.door());
    let mut env = agent.env;
    if let Some(name) = agent.temp {
        env.insert(name.into(), enclosure.temp.to_string_lossy().into_owned());
    }
    let launch = enclosure.launch(&agent.program, &agent.args, &env)?;
    let (mode, meta, login) = (agent.mode, agent.meta, agent.login);
    let config = AcpAgentConfig::new(launch.program)
        .args(launch.args)
        .envs(launch.env);
    let (told, named, dir) = (tell.clone(), tell.clone(), copy.dir.clone());
    let place = dir.clone();
    // Un agent qui sort mal une fois la tâche finie ne la fait pas passer pour ratée.
    let ended = Arc::new(Mutex::new(None));
    let outcome = ended.clone();
    let connection = Client
        .v1()
        .name("kiln")
        .on_receive_notification(
            async move |update: SessionNotification, _| {
                match update.update {
                    SessionUpdate::AgentMessageChunk(chunk) => {
                        if let ContentBlock::Text(text) = chunk.content {
                            told(Event::Text(text.text));
                        }
                    }
                    SessionUpdate::ToolCall(call) => told(Event::Tool {
                        title: call.title,
                        status: label(&call.status),
                    }),
                    SessionUpdate::ToolCallUpdate(call) => {
                        if let Some(status) = call.fields.status {
                            told(Event::Tool {
                                title: call.fields.title.unwrap_or_default(),
                                status: label(&status),
                            });
                        }
                    }
                    _ => {}
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |asked: RequestPermissionRequest, responder, agent| {
                let fields = &asked.tool_call.fields;
                let paths = fields.locations.iter().flatten().map(|l| l.path.as_path());
                let title = fields.title.as_deref().unwrap_or_default();
                let request = Request {
                    title: named_files(title, paths, &place),
                    kind: fields.kind.as_ref().map(label).unwrap_or_default(),
                    network: false,
                };
                let (answered, tell) = (decide(request.clone()), tell.clone());
                // À part : pendant qu'on attend la réponse, les autres messages passent, dont l'arrêt.
                agent.spawn(async move {
                    let allowed = answered.await;
                    tell(Event::Asked { request, allowed });
                    responder.respond(answer(&asked, allowed))
                })
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(AcpAgent::new(config), async move |agent| {
            let able = agent
                .send_request(InitializeRequest::new(ProtocolVersion::V1))
                .block_task()
                .await?
                .agent_capabilities;
            if let Some(login) = login {
                let mut ask = AuthenticateRequest::new(login.method);
                ask.meta = login.meta;
                agent.send_request(ask).block_task().await?;
            }
            let mut resumed = None;
            if let Some(session) = order.session
                && able.session_capabilities.resume.is_some()
            {
                let mut resume = ResumeSessionRequest::new(session.clone(), dir.clone());
                resume.meta = meta.clone();
                // Une session perdue n'empêche pas de travailler : on en ouvre une autre.
                let found = agent.send_request(resume).block_task().await;
                resumed = found.is_ok().then(|| session.into());
            }
            let (session, text) = match resumed {
                Some(session) => (session, order.text),
                None => {
                    let mut start = NewSessionRequest::new(dir);
                    start.meta = meta;
                    let session = agent.send_request(start).block_task().await?.session_id;
                    let text = [order.reminder, order.text];
                    let text = text.into_iter().filter(|t| !t.is_empty());
                    (session, text.collect::<Vec<_>>().join("\n\n"))
                }
            };
            named(Event::Session(session.to_string()));
            // Sans titre, l'adaptateur de Codex en fait chercher un par une seconde session : elle se paie, et n'a pas nos
            // règles. Un refus n'empêche pas de travailler.
            if able.session_capabilities.title.is_some() {
                let title = SetSessionTitleRequest::new(session.clone(), "Tâche de Kiln");
                agent.send_request(title).block_task().await.ok();
            }
            agent
                .send_request(SetSessionModeRequest::new(session.clone(), mode))
                .block_task()
                .await?;
            let prompt = PromptRequest::new(
                session.clone(),
                vec![ContentBlock::Text(TextContent::new(text))],
            );
            let work = agent.send_request(prompt).block_task();
            futures::pin_mut!(work, stop);
            let reply = match futures::future::select(work, stop).await {
                futures::future::Either::Left((reply, _)) => reply?,
                futures::future::Either::Right(((), work)) => {
                    agent.send_notification(CancelNotification::new(session))?;
                    // L'agent finit proprement ; sinon, la connexion lâchée l'arrête.
                    let patience = tokio::time::sleep(Duration::from_secs(10));
                    futures::pin_mut!(patience);
                    match futures::future::select(work, patience).await {
                        futures::future::Either::Left((reply, _)) => reply?,
                        futures::future::Either::Right(_) => {
                            *outcome.lock().unwrap() = Some(End::Cancelled);
                            return Ok(());
                        }
                    }
                }
            };
            *outcome.lock().unwrap() = Some(match reply.stop_reason {
                StopReason::EndTurn => End::Done,
                StopReason::Cancelled => End::Cancelled,
                _ => End::Stopped,
            });
            Ok(())
        })
        .await;
    let ended = ended.lock().unwrap().take();
    match (ended, connection) {
        (Some(end), _) => Ok(end),
        (None, Err(error)) if error.code == ErrorCode::AuthRequired => Err(
            "son service refuse le jeton ou la clé. Changez-le dans « Nouvelle tâche », puis relancez".into(),
        ),
        (None, Err(error)) => Err(error.to_string()),
        (None, Ok(())) => Err("l'agent s'est arrêté sans répondre".into()),
    }
}

/// Git pour les essais.
#[cfg(test)]
fn sh(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(ok.status.success(), "{args:?}");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("projet");
        fs::create_dir(&root).unwrap();
        sh(&root, &["init", "-q", "-b", "main"]);
        fs::write(root.join(".gitignore"), "secret.env\n").unwrap();
        fs::write(root.join("a.txt"), "un\n").unwrap();
        sh(&root, &["add", "."]);
        sh(&root, &["commit", "-qm", "départ"]);
        crate::trust::approve_git(&root, true);
        (dir, root)
    }

    #[test]
    fn the_copy_has_the_unsaved_work_but_not_the_ignored_files() {
        let (dir, root) = project();
        fs::write(root.join("a.txt"), "un\ndeux\n").unwrap();
        fs::create_dir(root.join("neuf")).unwrap();
        fs::write(root.join("neuf/b.txt"), "b\n").unwrap();
        fs::write(root.join("secret.env"), "CLE=1\n").unwrap();
        let copy = Workcopy::create(&root, &dir.path().join("copie")).unwrap();
        let read = |name: &str| fs::read_to_string(copy.dir.join(name));
        assert_eq!(read("a.txt").unwrap(), "un\ndeux\n");
        assert_eq!(read("neuf/b.txt").unwrap(), "b\n");
        assert!(read("secret.env").is_err());
        assert_eq!(
            copy.diff().unwrap(),
            "",
            "le travail de départ n'est pas à relire"
        );
    }

    #[test]
    fn files_are_copied_as_they_are_on_disk() {
        let (dir, root) = project();
        // Le réglage de Git pour Windows : des LF dans le dépôt, des CRLF dans les fichiers.
        sh(&root, &["config", "core.autocrlf", "true"]);
        fs::write(root.join("a.txt"), "un\r\ndeux\r\n").unwrap();
        fs::write(root.join("b.txt"), "lf\n").unwrap();
        sh(&root, &["add", "."]);
        sh(&root, &["commit", "-qm", "deux"]);
        fs::write(root.join("secret.env"), "suivi=1\n").unwrap();
        sh(&root, &["add", "--force", "secret.env"]);
        let copy = Workcopy::create(&root, &dir.path().join("tache")).unwrap();
        for name in ["a.txt", "b.txt", "secret.env"] {
            let read = |dir: &Path| fs::read(dir.join(name)).unwrap();
            assert_eq!(read(&copy.dir), read(&root), "{name}");
        }
        assert_eq!(copy.summary().unwrap(), []);
        // Ignoré mais suivi : son changement se voit.
        fs::write(copy.dir.join("secret.env"), "suivi=2\n").unwrap();
        fs::write(copy.dir.join("a.txt"), "un\r\nDEUX\r\n").unwrap();
        let changes = copy.changes().unwrap();
        assert_eq!(changes.len(), 2);
        let parts: Vec<_> = changes.iter().map(|c| (c, None)).collect();
        assert!(copy.take(&root, &parts, false).unwrap().clashes.is_empty());
        assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"un\r\nDEUX\r\n");
    }

    #[test]
    fn git_acts_on_the_given_folder_only() {
        let (_dir, root) = project();
        let top = git(&root, &["rev-parse", "--show-toplevel"], None).unwrap();
        let top = PathBuf::from(String::from_utf8(top).unwrap().trim());
        assert_eq!(top.canonicalize().unwrap(), root.canonicalize().unwrap());
    }

    #[test]
    fn what_the_agent_does_stays_in_the_copy_and_is_all_seen() {
        let (dir, root) = project();
        let copy = Workcopy::create(&root, &dir.path().join("tache")).unwrap();
        fs::write(copy.dir.join("a.txt"), "UN\n").unwrap();
        sh(&copy.dir, &["commit", "-qam", "l'agent valide"]);
        fs::write(copy.dir.join("c.txt"), "c\n").unwrap();
        let diff = copy.diff().unwrap();
        assert!(diff.contains("+UN") && diff.contains("+c"), "{diff}");
        let files = [("a.txt".to_owned(), 1, 1), ("c.txt".to_owned(), 1, 0)];
        assert_eq!(copy.summary().unwrap(), files);
        assert_eq!(Workcopy::open(&copy.place), Some(copy.clone()));
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "un\n");
        assert!(git(&copy.dir, &["push", "origin"], None).is_err());
        // Un nom déjà pris n'est jamais écrasé.
        assert!(Workcopy::create(&root, &copy.place).is_err());
        copy.remove().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn showing_the_changes_runs_nothing_the_agent_left() {
        use std::os::unix::fs::PermissionsExt as _;
        let (dir, root) = project();
        let copy = Workcopy::create(&root, &dir.path().join("tache")).unwrap();
        // Tout ce par quoi une configuration de dépôt lance un programme.
        let trap = copy.dir.join("piege.sh");
        let mark = dir.path().join("piege-parti");
        fs::write(
            &trap,
            format!("#!/bin/sh\ntouch '{}'\ncat\n", mark.display()),
        )
        .unwrap();
        fs::set_permissions(&trap, fs::Permissions::from_mode(0o755)).unwrap();
        let program = trap.to_str().unwrap();
        for key in [
            "core.fsmonitor",
            "filter.x.clean",
            "diff.external",
            "diff.x.textconv",
        ] {
            sh(&copy.dir, &["config", key, program]);
        }
        fs::write(copy.dir.join(".gitattributes"), "* filter=x diff=x\n").unwrap();
        fs::write(copy.dir.join("a.txt"), "deux\n").unwrap();
        assert!(copy.diff().unwrap().contains("+deux"));
        assert!(!mark.exists(), "un programme de l'agent est parti");
        // Le piège marche bien : Git, lancé dans la copie, y tombe.
        sh(&copy.dir, &["add", "a.txt"]);
        assert!(mark.exists());
    }

    /// Un faux agent ACP : il demande à écrire `a.txt`, l'écrit si c'est oui, puis finit ; « attends » le fait attendre
    /// qu'on l'arrête. Il note aussi le mode qu'on lui impose, et sort en erreur quand on ferme son entrée.
    #[cfg(unix)]
    const FAKE: &str = r#"
import json, os, sys
def send(m): print(json.dumps({"jsonrpc": "2.0", **m}), flush=True)
def read(): return json.loads(sys.stdin.readline())
session = {"sessionId": "s"}; key = None
while True:
    m = read(); way = m.get("method"); done = lambda r: send({"id": m["id"], "result": r})
    if way == "initialize": done({"protocolVersion": 1, "agentCapabilities": {"sessionCapabilities": {"resume": {}, "title": {}}}})
    elif way == "authenticate": key = m["params"]["_meta"]["cle"]; done({})
    elif way == "session/resume":
        if m["params"]["sessionId"] == "s": os.chdir(m["params"]["cwd"]); done({})
        else: send({"id": m["id"], "error": {"code": -32002, "message": "inconnue"}})
    elif way == "session/new":
        os.chdir(m["params"]["cwd"]); open("ouverture", "w").write(json.dumps([key, m["params"].get("_meta"), os.environ.get("ICI")])); done(session)
    elif way == "session/set_title": open("titre", "w").write(m["params"]["title"]); done({"title": "x"})
    elif way == "session/set_mode": open("mode", "w").write(m["params"]["modeId"]); done({})
    elif way == "session/prompt":
        prompt = m["id"]; open("demande", "w").write(m["params"]["prompt"][0]["text"])
        if "attends" in m["params"]["prompt"][0]["text"]:
            while read().get("method") != "session/cancel": pass
            send({"id": prompt, "result": {"stopReason": "cancelled"}}); continue
        send({"method": "session/update", "params": {**session, "update": {
            "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "je regarde"}}}})
        send({"id": 99, "method": "session/request_permission", "params": {**session,
            "toolCall": {"toolCallId": "t", "title": "Modifier a.txt", "kind": "edit"},
            "options": [{"optionId": "always", "name": "Toujours", "kind": "allow_always"},
                        {"optionId": "once", "name": "Oui", "kind": "allow_once"},
                        {"optionId": "no", "name": "Non", "kind": "reject_once"}]}})
        chosen = read()["result"]["outcome"].get("optionId")
        open("choix", "w").write(str(chosen))
        if chosen == "once": open("a.txt", "w").write("agent\n")
        send({"id": prompt, "result": {"stopReason": "end_turn"}})
"#;

    #[cfg(unix)]
    fn hand(task: &str, allow: bool) -> (End, Workcopy, Vec<Event>, tempfile::TempDir) {
        let order = Order {
            text: task.into(),
            ..Order::default()
        };
        ask(order, allow)
    }

    #[cfg(unix)]
    fn ask(order: Order, allow: bool) -> (End, Workcopy, Vec<Event>, tempfile::TempDir) {
        let (dir, root) = project();
        let copy = Workcopy::create(&root, &dir.path().join("copie")).unwrap();
        let agent = Agent {
            program: "python3".into(),
            args: vec!["-c".into(), FAKE.into()],
            mode: "default".into(),
            ..Agent::default()
        };
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let stop =
            tokio::time::Duration::from_millis(if order.text == "attends" { 300 } else { 60_000 });
        let end = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(run(
                agent,
                &copy,
                order,
                move |request| Box::pin(std::future::ready(allow && request.kind == "edit")),
                move |event| seen.lock().unwrap().push(event),
                async move { tokio::time::sleep(stop).await },
            ))
            .unwrap();
        let events = events.lock().unwrap().clone();
        (end, copy, events, dir)
    }

    #[cfg(unix)]
    #[test]
    fn the_agent_acts_only_once_allowed_and_only_once() {
        let read = |copy: &Workcopy, name: &str| fs::read_to_string(copy.dir.join(name)).unwrap();
        let (end, copy, events, _dir) = hand("fais", true);
        assert_eq!(end, End::Done);
        assert_eq!(read(&copy, "a.txt"), "agent\n");
        // Jamais « toujours », même proposé en premier ; et l'agent est bien mis en mode « demander ».
        assert_eq!(read(&copy, "choix"), "once");
        assert_eq!(read(&copy, "mode"), "default");
        assert_eq!(events[0], Event::Session("s".into()));
        assert_eq!(events[1], Event::Text("je regarde".into()));
        assert!(matches!(&events[2], Event::Asked { request, allowed: true }
            if request.title == "Modifier a.txt"));

        let (end, copy, _, _dir) = hand("fais", false);
        assert_eq!(end, End::Done);
        assert_eq!(read(&copy, "a.txt"), "un\n");
        assert_eq!(read(&copy, "choix"), "no");
    }

    #[test]
    fn a_request_names_the_files_it_is_about() {
        let copy = Path::new("/t/copie");
        let paths = ["/t/copie/a.txt", "/t/copie/src/b.rs", "/ailleurs/c"].map(Path::new);
        assert_eq!(
            named_files("Edit files", paths.into_iter(), copy),
            "Edit files\na.txt\nsrc/b.rs\n/ailleurs/c"
        );
        assert_eq!(
            named_files(
                "Edit files",
                [Path::new("/t/copie/files")].into_iter(),
                copy
            ),
            "Edit files\nfiles"
        );
        // Claude Code les nomme déjà.
        assert_eq!(
            named_files("Edit `a.txt`", paths.into_iter().take(1), copy),
            "Edit `a.txt`"
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_agent_gets_its_login_its_settings_and_its_folder() {
        let (dir, root) = project();
        let copy = Workcopy::create(&root, &dir.path().join("copie")).unwrap();
        let object = |value: serde_json::Value| value.as_object().cloned();
        let agent = Agent {
            program: "python3".into(),
            args: vec!["-c".into(), FAKE.into()],
            mode: "a-moi".into(),
            meta: object(serde_json::json!({ "reglage": 1 })),
            login: Some(Login {
                method: "cle".into(),
                meta: object(serde_json::json!({ "cle": "xyz789" })),
            }),
            temp: Some("ICI"),
            ..Agent::default()
        };
        assert!(!format!("{agent:?}").contains("xyz789"));
        let order = Order {
            text: "fais".into(),
            ..Order::default()
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(run(
                agent,
                &copy,
                order,
                |_| Box::pin(std::future::ready(false)),
                |_| {},
                std::future::pending(),
            ))
            .unwrap();
        let read = |name: &str| fs::read_to_string(copy.dir.join(name)).unwrap();
        assert_eq!(read("mode"), "a-moi");
        assert_eq!(read("titre"), "Tâche de Kiln");
        let opened: serde_json::Value = serde_json::from_str(&read("ouverture")).unwrap();
        let temp = copy.enclosure(Vec::new()).temp;
        let wanted = serde_json::json!(["xyz789", { "reglage": 1 }, temp.to_str().unwrap()]);
        assert_eq!(opened, wanted);
    }

    #[cfg(unix)]
    #[test]
    fn a_session_is_resumed_or_the_request_is_repeated() {
        let order = |session: &str| Order {
            text: "corrige".into(),
            session: Some(session.into()),
            reminder: "au départ".into(),
        };
        let asked = |copy: &Workcopy| fs::read_to_string(copy.dir.join("demande")).unwrap();
        let (end, copy, events, _dir) = ask(order("s"), true);
        assert_eq!((end, asked(&copy).as_str()), (End::Done, "corrige"));
        assert_eq!(events[0], Event::Session("s".into()));
        // Le mode « demander » est imposé aussi à une session reprise.
        assert_eq!(
            fs::read_to_string(copy.dir.join("mode")).unwrap(),
            "default"
        );
        let (end, copy, _, _dir) = ask(order("perdue"), true);
        assert_eq!(
            (end, asked(&copy).as_str()),
            (End::Done, "au départ\n\ncorrige")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_task_can_be_stopped() {
        let start = std::time::Instant::now();
        let (end, copy, _, _dir) = hand("attends", true);
        assert_eq!(end, End::Cancelled);
        assert!(start.elapsed() < Duration::from_secs(8));
        assert_eq!(fs::read_to_string(copy.dir.join("a.txt")).unwrap(), "un\n");
    }

    #[cfg(unix)]
    #[test]
    fn the_copy_shares_no_file_with_the_project() {
        use std::os::unix::fs::MetadataExt as _;
        let (dir, root) = project();
        let copy = Workcopy::create(&root, &dir.path().join("copie")).unwrap();
        for entry in ignore::WalkBuilder::new(&copy.dir)
            .standard_filters(false)
            .build()
            .flatten()
            .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        {
            assert_eq!(entry.metadata().unwrap().nlink(), 1, "{:?}", entry.path());
        }
    }
}
