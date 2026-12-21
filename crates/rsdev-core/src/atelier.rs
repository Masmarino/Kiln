//! L'atelier : confier une tâche à un agent (Claude Code, Codex…) dans une copie du projet, puis relire ce qu'il a fait.
//!
//! L'agent se pilote par ACP (Agent Client Protocol). Il travaille dans un clone **indépendant** : un arbre de travail lié
//! partagerait `.git` (branches, crochets, configuration), et un clone local ordinaire partage par des liens physiques les
//! fichiers d'objets, qu'un agent pourrait donc abîmer. Rien ne revient dans le projet sans l'utilisateur.
//!
//! L'agent et ses commandes sont enfermés (voir [`enclos`]). Kiln suit la copie depuis un dépôt à part, que l'agent ne voit
//! pas : lancer Git dans la copie obéirait à une configuration qu'il a pu écrire, donc hors de l'enclos.

pub mod controles;
pub mod enclos;
pub mod outils;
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
        CancelNotification, ContentBlock, InitializeRequest, NewSessionRequest,
        PermissionOptionKind, PromptRequest, RequestPermissionOutcome, RequestPermissionRequest,
        RequestPermissionResponse, SelectedPermissionOutcome, SessionNotification, SessionUpdate,
        SetSessionModeRequest, StopReason, TextContent,
    },
};
use futures::future::BoxFuture;
use serde_json::json;

/// Le programme qui parle ACP, et ce qu'on ajoute à son environnement.
#[derive(Debug, Clone, Default)]
pub struct Agent {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// Les dossiers de son programme, qu'il doit pouvoir lire.
    pub read: Vec<PathBuf>,
}

/// Une demande d'accord de l'agent, avant d'agir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub title: String,
    /// Ce que l'agent veut faire, tel que le protocole le classe (`edit`, `execute`, `fetch`…).
    pub kind: String,
}

/// Ce que l'agent raconte en travaillant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Text(String),
    Tool { title: String, status: String },
    Asked { request: Request, allowed: bool },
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

impl Workcopy {
    /// Une copie déjà faite.
    pub fn open(place: &Path) -> Option<Self> {
        let place = place.canonicalize().ok()?;
        let copy = Self {
            dir: place.join("copie"),
            place,
        };
        copy.place.join("suivi.git").is_dir().then_some(copy)
    }

    /// Copie le projet `root` dans `place`, qui ne doit pas exister.
    pub fn create(root: &Path, place: &Path) -> Result<Self, String> {
        if place.symlink_metadata().is_ok() {
            return Err(format!("{} existe déjà", place.display()));
        }
        fs::create_dir_all(place).map_err(|e| e.to_string())?;
        // Sans lien : l'enclos compare des chemins réels.
        let place = place.canonicalize().map_err(|e| e.to_string())?;
        let copy = Self {
            dir: place.join("copie"),
            place,
        };
        match copy.fill(root) {
            Ok(()) => Ok(copy),
            Err(error) => {
                fs::remove_dir_all(&copy.place).ok();
                Err(error)
            }
        }
    }

    fn fill(&self, root: &Path) -> Result<(), String> {
        let (from, to) = (root.to_string_lossy(), self.dir.to_string_lossy());
        // `--no-hardlinks` : les objets sont recopiés, pas partagés.
        git(
            root,
            &["clone", "--quiet", "--no-hardlinks", "--", &from, &to],
            None,
        )?;
        // Sans dépôt d'origine, un `git push` de l'agent n'atteint pas le projet.
        git(&self.dir, &["remote", "remove", "origin"], None)?;
        let patch = git(root, &["diff", "HEAD", "--binary", "--no-ext-diff"], None)?;
        if !patch.is_empty() {
            git(&self.dir, &["apply", "--index", "--binary"], Some(&patch))?;
        }
        let new = git(
            root,
            &["ls-files", "--others", "--exclude-standard", "-z"],
            None,
        )?;
        for name in String::from_utf8_lossy(&new)
            .split('\0')
            .filter(|n| !n.is_empty())
        {
            let (from, to) = (root.join(name), self.dir.join(name));
            // Un lien pourrait mener hors du projet : il n'est pas suivi.
            if !from.symlink_metadata().is_ok_and(|m| m.is_file()) {
                continue;
            }
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::copy(&from, &to).map_err(|e| format!("{name} : {e}"))?;
        }
        // Le point de départ, deux fois : dans la copie pour l'agent, dans le suivi pour Kiln.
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

fn label<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Confie `task` à l'agent dans `copy`. `decide` répond à ses demandes, `tell` reçoit ce qu'il raconte, et `stop` l'arrête
/// dès qu'il se termine.
pub async fn run(
    agent: Agent,
    copy: &Workcopy,
    task: &str,
    decide: impl Fn(Request) -> BoxFuture<'static, bool> + Send + Sync + 'static,
    tell: impl Fn(Event) + Send + Sync + Clone + 'static,
    stop: impl Future<Output = ()> + Send,
) -> Result<End, String> {
    let launch = copy
        .enclosure(agent.read)
        .launch(&agent.program, &agent.args, &agent.env)?;
    let config = AcpAgentConfig::new(launch.program)
        .args(launch.args)
        .envs(launch.env);
    let (told, dir, task) = (tell.clone(), copy.dir.clone(), task.to_owned());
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
                let request = Request {
                    title: fields.title.clone().unwrap_or_default(),
                    kind: fields.kind.as_ref().map(label).unwrap_or_default(),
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
            agent
                .send_request(InitializeRequest::new(ProtocolVersion::V1))
                .block_task()
                .await?;
            // Les permissions et crochets personnels de Claude Code ne valent pas ici : seul le projet compte.
            let meta = json!({ "claudeCode": { "options": {
                "settingSources": ["project"],
                "allowDangerouslySkipPermissions": false,
            } } });
            let mut start = NewSessionRequest::new(dir);
            start.meta = meta.as_object().cloned();
            let session = agent.send_request(start).block_task().await?.session_id;
            // L'adaptateur démarre en « auto », où l'agent s'accorde beaucoup lui-même : on impose de demander.
            agent
                .send_request(SetSessionModeRequest::new(session.clone(), "default"))
                .block_task()
                .await?;
            let prompt = PromptRequest::new(
                session.clone(),
                vec![ContentBlock::Text(TextContent::new(task))],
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
session = {"sessionId": "s"}
while True:
    m = read(); way = m.get("method"); done = lambda r: send({"id": m["id"], "result": r})
    if way == "initialize": done({"protocolVersion": 1, "agentCapabilities": {}})
    elif way == "session/new": os.chdir(m["params"]["cwd"]); done(session)
    elif way == "session/set_mode": open("mode", "w").write(m["params"]["modeId"]); done({})
    elif way == "session/prompt":
        prompt = m["id"]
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
        let (dir, root) = project();
        let copy = Workcopy::create(&root, &dir.path().join("copie")).unwrap();
        let agent = Agent {
            program: "python3".into(),
            args: vec!["-c".into(), FAKE.into()],
            ..Agent::default()
        };
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let stop = tokio::time::Duration::from_millis(if task == "attends" { 300 } else { 60_000 });
        let end = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(run(
                agent,
                &copy,
                task,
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
        assert_eq!(events[0], Event::Text("je regarde".into()));
        assert!(matches!(&events[1], Event::Asked { request, allowed: true }
            if request.title == "Modifier a.txt"));

        let (end, copy, _, _dir) = hand("fais", false);
        assert_eq!(end, End::Done);
        assert_eq!(read(&copy, "a.txt"), "un\n");
        assert_eq!(read(&copy, "choix"), "no");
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
