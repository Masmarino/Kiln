//! Les tâches de l'atelier : ce qu'on a demandé, où elles en sont, et ce qu'elles ont raconté. Chacune a son dossier, avec sa
//! copie du projet ; on les retrouve au prochain lancement.

use std::{
    fs,
    path::{Path, PathBuf},
};

use futures::{
    FutureExt as _,
    channel::{mpsc, oneshot},
};
use serde::{Deserialize, Serialize};

use super::{Agent, End, Event, Request, Workcopy, controles::Checks, run};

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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub prompt: String,
    pub project: PathBuf,
    pub state: State,
    /// Le départ, en secondes depuis 1970, et la durée.
    pub started: u64,
    pub seconds: u64,
    pub journal: Vec<Line>,
    /// Ce que les contrôles ont dit, une fois la tâche finie.
    #[serde(default)]
    pub checks: Option<Checks>,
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
            state: State::Running,
            started: now(),
            seconds: 0,
            journal: Vec::new(),
            checks: None,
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

    /// Ajoute au journal ; les bouts d'une même réponse se suivent dans une seule ligne.
    pub fn say(&mut self, line: Line) {
        match (self.journal.last_mut(), line) {
            (Some(Line::Said(before)), Line::Said(more)) => before.push_str(&more),
            (_, line) => self.journal.push(line),
        }
        let excess = self.journal.len().saturating_sub(LINES);
        self.journal.drain(..excess);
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
    Said(String),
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

/// Prépare la copie puis lance l'agent, sur un fil à part.
pub fn start(record: &Record, store: &Path, agent: Agent) -> Live {
    let (send, signals) = mpsc::unbounded();
    let (stop, stopped) = oneshot::channel::<()>();
    let (project, place, prompt) = (
        record.project.clone(),
        record.place(store),
        record.prompt.clone(),
    );
    std::thread::spawn(move || {
        let ended = Workcopy::create(&project, &place).and_then(|copy| {
            let (ask, tell) = (send.clone(), send.clone());
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?
                .block_on(run(
                    agent,
                    &copy,
                    &prompt,
                    move |request| {
                        let (reply, answer) = oneshot::channel();
                        ask.unbounded_send(Signal::Asked { request, reply }).ok();
                        async move { answer.await.unwrap_or(false) }.boxed()
                    },
                    move |event| {
                        if let Event::Text(text) = event {
                            tell.unbounded_send(Signal::Said(text)).ok();
                        }
                    },
                    stopped.map(|_| ()),
                ))
        });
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
