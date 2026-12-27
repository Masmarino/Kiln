//! Les tâches de l'atelier : ce qu'on a demandé, où elles en sont, et ce qu'elles ont raconté. Chacune a son dossier, avec sa
//! copie du projet ; on les retrouve au prochain lancement.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use futures::{
    FutureExt as _,
    channel::{mpsc, oneshot},
};
use serde::{Deserialize, Serialize};

use crate::github::{corriger::fenced, issue::Source};

use super::{
    Agent, End, Event, Order, Request, Workcopy,
    controles::Checks,
    outils::Kind,
    relecture::{demande::Pull, distante},
    run,
};

const FILE: &str = "tache.json";
/// Le journal gardé : de quoi comprendre, pas de quoi remplir le disque.
const LINES: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Running,
    /// Finie : ses changements sont à relire.
    Review,
    Stopped,
    Failed(String),
}

/// Une ligne du journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Line {
    Said(String),
    /// Un accord demandé, et la réponse.
    Asked(String, bool),
    /// Une adresse que Kiln a refusé de joindre.
    Refused(String),
    /// Une adresse soumise à l'utilisateur, et sa réponse.
    Address(String, bool),
    /// Ce que l'utilisateur a renvoyé à l'agent.
    Sent(String),
}

/// Une remarque de l'utilisateur sur un bloc.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remark {
    pub path: String,
    pub line: usize,
    /// Les lignes changées, avec leur signe, telles qu'elles étaient à l'écran.
    pub code: String,
    pub text: String,
}

/// Le message qui porte ces remarques à l'agent.
pub fn letter(remarks: &[Remark]) -> String {
    /// De quoi reconnaître le bloc ; l'agent a le fichier.
    const LINES: usize = 30;
    let mut out = String::from("J'ai relu tes changements. Voici mes remarques.\n");
    for remark in remarks {
        let mut code: Vec<&str> = remark.code.lines().take(LINES).collect();
        if remark.code.lines().count() > LINES {
            code.push("…");
        }
        out.push_str(&format!(
            "\n## {}, ligne {}\n\n{}\n\n{}\n",
            remark.path,
            remark.line,
            fenced("diff", &code.join("\n")),
            remark.text.trim()
        ));
    }
    out
}

/// La pull request à corriger, dont la tâche reprend le code au lieu de celui du projet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    pub number: u32,
    /// Son dernier commit quand la tâche a été préparée.
    pub commit: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub prompt: String,
    pub project: PathBuf,
    /// Celui qui y travaille, du début à la fin : sa session n'est qu'à lui.
    #[serde(default)]
    pub agent: Kind,
    pub state: State,
    /// Le départ, en secondes depuis 1970, et la durée.
    pub started: u64,
    pub seconds: u64,
    pub journal: Vec<Line>,
    /// Ce que les contrôles ont dit, une fois la tâche finie.
    #[serde(default)]
    pub checks: Option<Checks>,
    /// La session de l'agent, pour qu'il reprenne là où il en était.
    #[serde(default)]
    pub session: Option<String>,
    /// Les remarques pas encore envoyées.
    #[serde(default)]
    pub remarks: Vec<Remark>,
    /// Les adresses permises à cette tâche, en plus de celles du projet.
    #[serde(default)]
    pub hosts: BTreeSet<String>,
    /// La pull request où ses changements sont partis.
    #[serde(default)]
    pub pull: Option<Pull>,
    /// L'issue d'où elle vient.
    #[serde(default)]
    pub issue: Option<Source>,
    /// La pull request qu'elle corrige : ses changements partent dans `pull`, pas dans le projet.
    #[serde(default)]
    pub from: Option<Start>,
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Record {
    pub fn new(project: &Path, prompt: &str) -> Self {
        Self {
            id: uuid::Uuid::new_v4().simple().to_string(),
            prompt: prompt.trim().to_owned(),
            project: project.to_owned(),
            agent: Kind::default(),
            state: State::Running,
            started: now(),
            seconds: 0,
            journal: Vec::new(),
            checks: None,
            session: None,
            remarks: Vec::new(),
            hosts: BTreeSet::new(),
            pull: None,
            issue: None,
            from: None,
        }
    }

    /// La première ligne de la demande, raccourcie.
    pub fn title(&self) -> String {
        let line = self.prompt.lines().next().unwrap_or_default();
        match line.char_indices().nth(60) {
            Some((cut, _)) => format!("{}…", line[..cut].trim_end()),
            None => line.to_owned(),
        }
    }

    /// La dernière réponse de l'agent : en général, le résumé de ce qu'il a fait.
    pub fn conclusion(&self) -> &str {
        (self.journal.iter().rev())
            .find_map(|line| match line {
                Line::Said(text) => Some(text.trim()),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// Ajoute au journal ; les bouts d'une même réponse se suivent dans une seule ligne.
    pub fn say(&mut self, line: Line) {
        match (self.journal.last_mut(), line) {
            (Some(Line::Said(before)), Line::Said(more)) => before.push_str(&more),
            (_, line) => self.journal.push(line),
        }
        let excess = self.journal.len().saturating_sub(LINES);
        self.journal.drain(..excess);
    }

    /// Le journal par tours, le plus récent d'abord : une demande, et ce qu'elle a donné.
    pub fn turns(&self) -> impl Iterator<Item = &[Line]> {
        let starts = |ix: &usize| *ix == 0 || matches!(self.journal[*ix], Line::Sent(_));
        let mut end = self.journal.len();
        let cuts: Vec<usize> = (0..end).filter(starts).collect();
        cuts.into_iter().rev().map(move |from| {
            let turn = &self.journal[from..end];
            end = from;
            turn
        })
    }

    /// Repart pour un tour : les contrôles d'avant ne valent plus.
    pub fn again(&mut self, text: &str) {
        self.say(Line::Sent(text.trim().to_owned()));
        self.state = State::Running;
        self.started = now();
        self.seconds = 0;
        self.checks = None;
    }

    pub fn save(&self, store: &Path) -> Result<(), String> {
        let dir = store.join(&self.id);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        // Remplacé d'un coup : une coupure ne laisse pas une tâche illisible.
        let draft = dir.join("tache.json.tmp");
        fs::write(&draft, text)
            .and_then(|()| fs::rename(&draft, dir.join(FILE)))
            .map_err(|e| e.to_string())
    }

    fn place(&self, store: &Path) -> PathBuf {
        store.join(&self.id).join("travail")
    }

    /// La copie où l'agent a travaillé, si elle est encore là.
    pub fn workcopy(&self, store: &Path) -> Option<Workcopy> {
        Workcopy::open(&self.place(store))
    }

    /// Oublie la tâche et sa copie.
    pub fn remove(&self, store: &Path) -> Result<(), String> {
        // Le nom vient d'un fichier : il ne doit désigner qu'un dossier du magasin.
        if uuid::Uuid::parse_str(&self.id).is_err() {
            return Err("tâche inconnue".into());
        }
        fs::remove_dir_all(store.join(&self.id)).map_err(|e| e.to_string())
    }
}

/// Les tâches de `project`, la plus récente d'abord. Celles que la fermeture de Kiln a coupées sont arrêtées.
pub fn list(store: &Path, project: &Path) -> Vec<Record> {
    let mut found: Vec<Record> = fs::read_dir(store)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let text = fs::read(entry.path().join(FILE)).ok()?;
            let mut record: Record = serde_json::from_slice(&text).ok()?;
            let named = entry.file_name().to_str() == Some(record.id.as_str());
            if record.state == State::Running {
                record.state = State::Stopped;
            }
            (named && record.project == project).then_some(record)
        })
        .collect();
    found.sort_by_key(|r| std::cmp::Reverse(r.started));
    found
}

/// Ce qu'une tâche en cours envoie à l'interface.
pub enum Signal {
    Session(String),
    Said(String),
    /// Une adresse que Kiln a refusé de joindre.
    Refused(String),
    /// L'agent attend une réponse. Lâcher `reply` sans répondre vaut un refus.
    Asked {
        request: Request,
        reply: oneshot::Sender<bool>,
    },
    Ended(State),
}

/// Une tâche en cours. La lâcher l'arrête.
pub struct Live {
    pub signals: mpsc::UnboundedReceiver<Signal>,
    pub stop: oneshot::Sender<()>,
}

/// Les copies où un agent travaille. Arrêté, il met jusqu'à dix secondes à partir : un autre ne doit pas le croiser.
static BUSY: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

struct Busy(PathBuf);

impl Busy {
    fn wait(place: &Path) -> Self {
        while !lock().insert(place.to_owned()) {
            std::thread::sleep(Duration::from_millis(100));
        }
        Self(place.to_owned())
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        lock().remove(&self.0);
    }
}

fn lock() -> std::sync::MutexGuard<'static, BTreeSet<PathBuf>> {
    BUSY.lock().unwrap_or_else(|e| e.into_inner())
}

/// Lance l'agent, sur un fil à part : sur la demande de la tâche, dans une copie neuve, ou sur `next`, dans la même.
pub fn start(record: &Record, store: &Path, agent: Agent, next: Option<&str>) -> Live {
    let (send, signals) = mpsc::unbounded();
    let (stop, stopped) = oneshot::channel::<()>();
    let (project, place) = (record.project.clone(), record.place(store));
    let again = next.is_some();
    let from = (record.from.clone()).map(|start| {
        let repository = record.pull.as_ref().map(|pull| pull.repository.clone());
        (repository.unwrap_or_default(), start.commit)
    });
    let order = match next {
        None => Order {
            text: record.prompt.clone(),
            ..Order::default()
        },
        Some(text) => Order {
            // Il a pu être refusé des blocs : la copie n'est plus ce qu'il en a laissé.
            text: format!(
                "{}\n\nDes changements ont pu être retirés de ces fichiers depuis ton dernier passage : relis-les avant d'y toucher.",
                text.trim()
            ),
            session: record.session.clone(),
            reminder: format!(
                "Tu as déjà travaillé dans ce dossier sur cette demande :\n\n{}",
                record.prompt
            ),
        },
    };
    std::thread::spawn(move || {
        let busy = Busy::wait(&place);
        let copy = if again {
            Workcopy::open(&place).ok_or_else(|| "la copie de cette tâche n'existe plus".into())
        } else if let Some((repository, commit)) = from {
            distante::obtain(&project, &repository, &commit)
                .and_then(|()| Workcopy::create_at(&project, &place, &commit))
        } else {
            Workcopy::create(&project, &place)
        };
        let ended = copy.and_then(|copy| {
            let (ask, tell) = (send.clone(), send.clone());
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?
                .block_on(run(
                    agent,
                    &copy,
                    order,
                    move |request| {
                        let (reply, answer) = oneshot::channel();
                        ask.unbounded_send(Signal::Asked { request, reply }).ok();
                        async move { answer.await.unwrap_or(false) }.boxed()
                    },
                    move |event| {
                        let signal = match event {
                            Event::Text(text) => Signal::Said(text),
                            Event::Session(session) => Signal::Session(session),
                            Event::Refused(host) => Signal::Refused(host),
                            _ => return,
                        };
                        tell.unbounded_send(signal).ok();
                    },
                    stopped.map(|_| ()),
                ))
        });
        drop(busy);
        let state = match ended {
            Ok(End::Done) => State::Review,
            Ok(End::Cancelled) => State::Stopped,
            Ok(End::Stopped) => State::Failed("l'agent s'est arrêté avant la fin".into()),
            Err(error) => State::Failed(error),
        };
        send.unbounded_send(Signal::Ended(state)).ok();
    });
    Live { signals, stop }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_from_before_codex_belongs_to_claude() {
        let mut record = Record::new(Path::new("/p"), "x");
        record.agent = Kind::Codex;
        let mut text = serde_json::to_value(&record).unwrap();
        assert_eq!(
            serde_json::from_value::<Record>(text.clone()).unwrap(),
            record
        );
        text.as_object_mut().unwrap().remove("agent");
        let old: Record = serde_json::from_value(text).unwrap();
        assert_eq!(old.agent, Kind::Claude);
    }

    #[test]
    fn tasks_come_back_after_a_restart() {
        let store = tempfile::tempdir().unwrap();
        let project = Path::new("/p");
        let mut first = Record::new(project, "Corriger\nle détail");
        first.started = 1;
        first.say(Line::Said("je ".into()));
        first.say(Line::Said("regarde".into()));
        first.say(Line::Asked("npm test".into(), true));
        first.state = State::Review;
        let second = Record::new(project, "Encore en cours");
        let other = Record::new(Path::new("/autre"), "Ailleurs");
        for record in [&first, &second, &other] {
            record.save(store.path()).unwrap();
        }
        let found = list(store.path(), project);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].state, State::Stopped, "coupée par la fermeture");
        assert_eq!(found[1], first);
        assert_eq!(found[1].title(), "Corriger");
        assert_eq!(
            found[1].journal,
            [
                Line::Said("je regarde".into()),
                Line::Asked("npm test".into(), true)
            ]
        );
        found[1].remove(store.path()).unwrap();
        assert_eq!(list(store.path(), project).len(), 1);
    }

    #[test]
    fn remarks_are_sent_with_their_code_and_survive_a_restart() {
        let store = tempfile::tempdir().unwrap();
        let mut record = Record::new(Path::new("/p"), "Corriger");
        record.state = State::Review;
        record.session = Some("s".into());
        record.remarks.push(Remark {
            path: "a.md".into(),
            line: 4,
            code: "-un\n+```sh".into(),
            text: " Garde l'ancien nom.\n".into(),
        });
        record.save(store.path()).unwrap();
        let mut found = list(store.path(), Path::new("/p")).remove(0);
        assert_eq!(found, record);
        let letter = letter(&found.remarks);
        assert!(
            letter.ends_with(
                "\n## a.md, ligne 4\n\n````diff\n-un\n+```sh\n````\n\nGarde l'ancien nom.\n"
            ),
            "{letter}"
        );
        found.checks = Some(Checks::default());
        found.again(&letter);
        assert_eq!(
            (found.state.clone(), found.checks.clone()),
            (State::Running, None)
        );
        found.say(Line::Said("fait".into()));
        found.again("encore");
        let turns: Vec<usize> = found.turns().map(<[Line]>::len).collect();
        assert_eq!(turns, [1, 2]);
        assert_eq!(found.turns().next().unwrap(), [Line::Sent("encore".into())]);
        // Une tâche d'avant les remarques se relit.
        let mut old = serde_json::to_value(&record).unwrap();
        for key in ["checks", "session", "remarks"] {
            old.as_object_mut().unwrap().remove(key);
        }
        assert!(
            serde_json::from_value::<Record>(old)
                .unwrap()
                .remarks
                .is_empty()
        );
    }

    #[test]
    fn two_agents_never_share_a_copy() {
        let place = Path::new("/essai/deux-agents");
        let first = Busy::wait(place);
        let second = std::thread::spawn(move || drop(Busy::wait(place)));
        std::thread::sleep(Duration::from_millis(250));
        assert!(!second.is_finished());
        drop(first);
        second.join().unwrap();
    }

    #[test]
    fn a_forged_record_removes_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let (store, kept) = (dir.path().join("taches"), dir.path().join("important"));
        fs::create_dir_all(&store).unwrap();
        fs::create_dir(&kept).unwrap();
        let mut record = Record::new(Path::new("/p"), "x");
        record.id = "../important".into();
        assert!(record.remove(&store).is_err() && kept.exists());
    }

    #[test]
    fn a_long_request_has_a_short_title() {
        let record = Record::new(Path::new("/p"), &"é".repeat(80));
        assert_eq!(record.title(), format!("{}…", "é".repeat(60)));
    }
}
