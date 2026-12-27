//! Le panneau « Atelier » : confier une tâche à un agent dans une copie du projet, suivre, accorder, arrêter.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    path::PathBuf,
};

use futures::{StreamExt as _, channel::oneshot};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState, Textarea, TextareaState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rsdev_core::atelier::relecture::demande::{Job, Published, Pull};
use rsdev_core::atelier::{
    Agent, Request, Workcopy,
    controles::{self, Added, Checks, Outcome, Run},
    echecs::Blame,
    outils::{self, Kind, Missing},
    taches::{self, Line, Record, Remark, Signal, State},
};
use rsdev_core::github::issue::{Brief, Origin};

use crate::{
    appearance::{MONO, file_badge, icon},
    background,
    widgets::{empty_state, lit},
};

pub enum AtelierEvent {
    /// Une tâche demande à partir : le projet doit être enregistré d'abord.
    Start,
    /// L'utilisateur accepte que cet agent envoie du code de ce projet à son fournisseur.
    Consent(Kind),
    /// L'agent des prochaines tâches : le garder.
    Choose(Kind),
    /// Les adresses permises au projet ont changé : les garder.
    Hosts(BTreeSet<String>),
    /// Relire les changements de cette tâche, dans cette copie.
    Review(Box<Record>, Workcopy),
}

/// Les accords attendus, dans l'ordre.
type Asked = VecDeque<(Request, oneshot::Sender<bool>)>;

/// Jusqu'où vaut une réponse.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reply {
    No,
    /// Une fois pour une action ; pour toute la tâche, quand c'est une adresse.
    Yes,
    /// Une adresse, pour toutes les tâches du projet.
    Project,
}

/// Une tâche en cours : les accords qu'elle attend, dans l'ordre. La lâcher l'arrête et refuse le reste.
struct Running {
    asked: Asked,
    _stop: oneshot::Sender<()>,
    _reading: Task<()>,
}

/// Des contrôles en cours, et l'étape où ils en sont. Les lâcher les arrête.
struct Checking {
    step: String,
    asked: Asked,
    stop: Option<oneshot::Sender<()>>,
    /// L'audit et les tests sont finis : il ne reste qu'à comparer avec le code de départ.
    found: bool,
    /// Ce qu'on a demandé sans attendre la fin.
    then: Option<Then>,
    _reading: Task<()>,
}

/// Un geste qui attend que la copie soit remise en ordre.
enum Then {
    Review,
    /// La demande à l'agent, et ce qu'on en montre.
    Follow(String, String),
}

/// Les fichiers changés, avec leurs lignes ajoutées et retirées.
type Changes = Vec<(String, usize, usize)>;

pub struct Atelier {
    root: Option<PathBuf>,
    store: Option<PathBuf>,
    /// Le projet est approuvé, et l'envoi de son code accepté pour ces agents.
    trusted: bool,
    consents: BTreeSet<Kind>,
    /// Les adresses permises à toutes les tâches du projet.
    hosts: BTreeSet<String>,
    /// Chaque agent, prêt ou ce qui lui manque. Absent : on le cherche.
    agents: BTreeMap<Kind, Result<Agent, Vec<Missing>>>,
    /// Celui des prochaines tâches.
    kind: Kind,
    checking: Option<Task<()>>,
    installing: bool,
    error: Option<SharedString>,
    records: Vec<Record>,
    running: HashMap<String, Running>,
    changes: HashMap<String, Changes>,
    controls: HashMap<String, Checking>,
    /// La commande dont on lit la sortie.
    unfolded: Option<(String, usize)>,
    /// La tâche montrée ; aucune : le formulaire d'une nouvelle.
    selected: Option<String>,
    /// La suppression demandée une première fois.
    confirming: Option<String>,
    /// La tâche dont la demande, longue, est montrée en entier.
    whole: Option<String>,
    prompt: Entity<TextareaState>,
    /// Ce que GitHub a donné pour la demande.
    brief: Option<Brief>,
    /// La suite à demander à l'agent de la tâche montrée.
    next: Entity<TextareaState>,
    token: Entity<InputState>,
}

impl EventEmitter<AtelierEvent> for Atelier {}

fn duration(seconds: u64) -> String {
    match seconds {
        0 => "moins d'une seconde".to_owned(),
        s if s < 60 => format!("{s} s"),
        s if s < 3600 => format!("{} min", s / 60),
        s => format!("{} h {:02}", s / 3600, s % 3600 / 60),
    }
}

fn many(count: usize, one: &str, more: &str) -> String {
    format!("{count} {}", if count < 2 { one } else { more })
}

/// Ce qu'on dit à l'agent d'un test qui échoue, avec la fin de sa sortie.
fn broken(run: &Run) -> String {
    let from = run.output.len().saturating_sub(80);
    let output: Vec<String> = (run.output[from..].iter())
        .map(|line| format!("    {line}"))
        .collect();
    let names = |names: &[String]| {
        let shown = names.iter().take(50).map(|name| format!("- {name}\n"));
        let more = names.len().saturating_sub(50);
        let more = (more > 0).then(|| format!("- et {more} autres\n"));
        shown.chain(more).collect::<String>()
    };
    let mut told = String::new();
    if let Some(tests) = run.blame.as_ref().and_then(Blame::tests) {
        let aside = if tests.broken.is_empty() {
            ""
        } else {
            ", laisse-les de côté"
        };
        for (said, list) in [
            (
                "Ces échecs viennent de tes changements".to_owned(),
                &tests.broken,
            ),
            (
                "Ces tests ne tournaient pas avant ta tâche, le code ne compilait pas".to_owned(),
                &tests.idle,
            ),
            (
                format!("Ceux-ci étaient déjà là avant ta tâche{aside}"),
                &tests.already,
            ),
            (
                format!("Ceux-ci sont instables, ils réussissent une fois sur l'autre{aside}"),
                &tests.unstable,
            ),
        ] {
            if !list.is_empty() {
                told += &format!("{said} :\n{}\n", names(list));
            }
        }
    }
    format!(
        "La commande `{}` échoue après tes changements. Trouve pourquoi et corrige.\n\n{told}La fin de sa sortie :\n\n{}",
        run.command,
        output.join("\n")
    )
}

/// Au-delà, on compte sans énumérer.
const SHOWN: usize = 12;

/// Ce que la comparaison avec le code de départ a donné, puis les tests de chaque sorte.
fn verdict(blame: &Blame) -> (String, Vec<(&'static str, &[String])>) {
    let tests = match blame {
        Blame::Tests(tests) => tests,
        other => {
            let said = match other {
                Blame::Broken => {
                    "Cassé par la tâche : la commande n'échouait pas au départ.".into()
                }
                Blame::Unstable => {
                    "Instable : la commande réussit une fois sur l'autre, sur le même code.".into()
                }
                Blame::Unclear(why) => {
                    format!("Cassé par la tâche ou non ? Kiln ne sait pas : {why}.")
                }
                Blame::Tests(_) => String::new(),
            };
            return (said, Vec::new());
        }
    };
    let named = tests.named();
    let [broken, already, unstable, idle] = if named {
        [
            ("test cassé par la tâche", "tests cassés par la tâche"),
            ("test échouait déjà", "tests échouaient déjà"),
            ("test instable", "tests instables"),
            (
                "test ne tournait pas au départ, le code n'y compilait pas",
                "tests ne tournaient pas au départ, le code n'y compilait pas",
            ),
        ]
    } else {
        [
            ("échec dû à la tâche", "échecs dus à la tâche"),
            ("échec déjà là au départ", "échecs déjà là au départ"),
            ("échec instable", "échecs instables"),
            (
                "test ne tournait pas au départ",
                "tests ne tournaient pas au départ",
            ),
        ]
    };
    let kinds: Vec<_> = [
        ("Cassé", broken, &tests.broken),
        ("Ne tournait pas", idle, &tests.idle),
        ("Échouait déjà", already, &tests.already),
        ("Instable", unstable, &tests.unstable),
    ]
    .into_iter()
    .filter(|(_, _, names)| !names.is_empty())
    .collect();
    let said: Vec<String> = kinds
        .iter()
        .map(|(_, (one, more), names)| many(names.len(), one, more))
        .collect();
    let lists = kinds.into_iter().map(|(kind, _, names)| (kind, &names[..]));
    (said.join(", "), lists.collect())
}

impl Atelier {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        background::register(cx.weak_entity(), cx);
        let (prompt, next, token) = Self::fields(window, cx);
        Self {
            root: None,
            store: None,
            trusted: false,
            consents: BTreeSet::new(),
            hosts: BTreeSet::new(),
            agents: BTreeMap::new(),
            kind: Kind::default(),
            checking: None,
            installing: false,
            error: None,
            records: Vec::new(),
            running: HashMap::new(),
            changes: HashMap::new(),
            controls: HashMap::new(),
            unfolded: None,
            selected: None,
            confirming: None,
            whole: None,
            prompt,
            brief: None,
            next,
            token,
        }
    }

    /// Le champ de la demande : plus haut pour une issue, qu'il faut pouvoir relire.
    fn prompt_field(
        rows: usize,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(rows)
                .placeholder("Le test de la moyenne échoue : trouve pourquoi et corrige")
                .default_value(text)
        })
    }

    /// Prépare une tâche à partir d'une issue, ou d'une pull request à corriger. Rien ne part avant « Confier la tâche ».
    pub fn hand(&mut self, brief: Brief, window: &mut Window, cx: &mut Context<Self>) {
        // Ce qu'on avait commencé à écrire reste, à la suite ; une demande précédente, elle, est remplacée.
        let mine = self.prompt.read(cx).value().trim().to_owned();
        let mut text = brief.prompt.clone();
        if self.brief.is_none() && !mine.is_empty() {
            text.push_str(&format!("\n\n{mine}"));
        }
        self.prompt = Self::prompt_field(8, text, window, cx);
        self.brief = Some(brief);
        self.selected = None;
        self.error = None;
        cx.notify();
    }

    /// La tâche que décrit le formulaire.
    fn record(&self, root: &std::path::Path, prompt: &str) -> Record {
        let mut record = Record::new(root, prompt);
        record.agent = self.kind;
        match self.brief.as_ref().map(|brief| brief.origin.clone()) {
            Some(Origin::Issue(source)) => record.issue = Some(source),
            Some(Origin::Pull(pull, start)) => {
                (record.pull, record.from) = (Some(pull), Some(start));
            }
            None => {}
        }
        record
    }

    fn drop_brief(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.brief = None;
        self.prompt = Self::prompt_field(5, String::new(), window, cx);
        cx.notify();
    }

    /// D'où vient la demande, et ce qu'il faut savoir avant de l'envoyer.
    fn render_brief(&self, cx: &mut Context<Self>) -> Option<Div> {
        let brief = self.brief.as_ref()?;
        let mut notes = Vec::new();
        if !brief.member {
            let who = if brief.author.contains(", ") {
                "ne sont pas membres"
            } else {
                "n'est pas membre"
            };
            notes.push(format!(
                "{} {who} du dépôt : relisez tout, ce texte part à l'agent.",
                brief.author
            ));
        }
        let (sign, origin) = match &brief.origin {
            Origin::Issue(source) => (
                "circle-alert",
                format!(
                    "Issue #{} de {}, écrite par {}",
                    source.number, source.repository, brief.author
                ),
            ),
            Origin::Pull(pull, start) => {
                notes.push(
                    "L'agent part du code de cette pull request, pas de votre dossier.".into(),
                );
                (
                    "git-pull-request",
                    format!(
                        "Pull request #{} de {}, branche {}",
                        start.number, pull.repository, pull.branch
                    ),
                )
            }
        };
        if brief.hidden {
            notes.push("Kiln a retiré du texte que GitHub n'affiche pas.".to_owned());
        }
        if brief.cut {
            notes.push("Le texte était trop long : la fin est coupée.".to_owned());
        }
        match brief.others {
            0 => {}
            1 => notes.push("Un commentaire d'une personne extérieure n'est pas repris.".into()),
            n => notes.push(format!(
                "{n} commentaires de personnes extérieures ne sont pas repris."
            )),
        }
        Some(
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .child(icon(sign).small().text_color(cx.theme().success))
                        .child(div().text_sm().child(origin))
                        .child(
                            Button::new("atelier-drop-issue")
                                .icon(icon("x"))
                                .xsmall()
                                .ghost()
                                .tooltip("Abandonner cette demande")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.drop_brief(window, cx)),
                                ),
                        ),
                )
                .children((!notes.is_empty()).then(|| {
                    Self::note(notes.join(" "), cx)
                        .when(!brief.member, |d| d.text_color(cx.theme().warning))
                })),
        )
    }

    fn fields(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (
        Entity<TextareaState>,
        Entity<TextareaState>,
        Entity<InputState>,
    ) {
        (
            Self::prompt_field(5, String::new(), window, cx),
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(2)
                    .placeholder("Ajoute aussi un test pour une liste vide")
            }),
            cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .placeholder("Collez-le ici")
            }),
        )
    }

    /// Reprend sa place dans un onglet, peut-être d'une autre fenêtre : ses champs tiennent à la leur.
    pub fn adopt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.prompt, self.next, self.token) = Self::fields(window, cx);
        self.brief = None;
        cx.notify();
    }

    pub fn root(&self) -> Option<&std::path::Path> {
        self.root.as_deref()
    }

    /// Une tâche ou ses contrôles tournent.
    pub fn busy(&self) -> bool {
        !self.running.is_empty() || !self.controls.is_empty()
    }

    /// Fait comme si une tâche tournait : l'agent n'est pas là dans les tests.
    #[cfg(test)]
    pub fn pretend(&mut self, prompt: &str) -> String {
        let root = self.root.clone().unwrap();
        self.store = Some(root.join("taches"));
        let record = Record::new(&root, prompt);
        let id = record.id.clone();
        self.records.push(record);
        self.running.insert(
            id.clone(),
            Running {
                asked: Default::default(),
                _stop: oneshot::channel().0,
                _reading: Task::ready(()),
            },
        );
        id
    }

    #[cfg(test)]
    pub fn finish(&mut self, id: &str, cx: &mut Context<Self>) {
        self.end(id, State::Failed("essai".into()), cx);
    }

    #[cfg(test)]
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// Ce qu'on perdrait à tout arrêter : l'identifiant et le titre. Une comparaison, elle, se refait.
    pub fn working(&self) -> Vec<(String, String)> {
        (self.records.iter())
            .filter(|r| self.running.contains_key(&r.id) || self.held(&r.id))
            .map(|r| (r.id.clone(), r.title()))
            .collect()
    }

    pub fn select(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.records.iter().any(|r| r.id == id) {
            self.selected = Some(id.to_owned());
            cx.notify();
        }
    }

    fn tell(&self, id: &str, said: String, cx: &mut Context<Self>) {
        if let Some(root) = &self.root {
            background::tell(root, id, said, cx);
        }
    }

    /// Change de projet. Un atelier au travail n'en change pas : `background` le garde.
    pub fn set_project(&mut self, root: PathBuf) {
        self.running.clear();
        self.controls.clear();
        self.changes.clear();
        self.records.clear();
        self.selected = None;
        self.brief = None;
        self.consents.clear();
        self.hosts.clear();
        self.root = Some(root);
        self.store = None;
    }

    pub fn set_trusted(&mut self, trusted: bool) {
        self.trusted = trusted;
        if trusted {
            return;
        }
        self.controls.clear();
        for (id, running) in self.running.drain() {
            drop(running);
            let Some(record) = self.records.iter_mut().find(|r| r.id == id) else {
                continue;
            };
            record.seconds = taches::now().saturating_sub(record.started);
            record.state = State::Stopped;
            if let Some(store) = &self.store {
                // À défaut, elle sera relue comme arrêtée : c'est le cas de toute tâche restée en cours.
                record.save(store).ok();
            }
        }
    }

    pub fn set_consents(&mut self, consents: BTreeSet<Kind>) {
        self.consents = consents;
    }

    pub fn set_kind(&mut self, kind: Kind) {
        self.kind = kind;
    }

    fn choose(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if self.kind != kind {
            self.kind = kind;
            self.error = None;
            // Ce qui y est collé est pour l'autre.
            self.token
                .update(cx, |field, cx| field.set_value("", window, cx));
            cx.emit(AtelierEvent::Choose(kind));
        }
        cx.notify();
    }

    pub fn set_hosts(&mut self, hosts: BTreeSet<String>) {
        self.hosts = hosts;
    }

    /// N'est plus permise au projet. Une tâche en cours garde ce qu'elle avait au départ.
    fn forget_host(&mut self, host: &str, cx: &mut Context<Self>) {
        if self.hosts.remove(host) {
            cx.emit(AtelierEvent::Hosts(self.hosts.clone()));
            cx.notify();
        }
    }

    /// Les adresses que cette tâche peut joindre, en plus des dépôts de paquets.
    fn opened(&self, record: &Record) -> Vec<String> {
        self.hosts.union(&record.hosts).cloned().collect()
    }

    /// Ce que cette tâche, ou ses contrôles, attendent de l'utilisateur.
    fn asked(&self, id: &str) -> Option<&Request> {
        let running = self.running.get(id).and_then(|r| r.asked.front());
        let asked = running.or_else(|| self.controls.get(id).and_then(|c| c.asked.front()));
        asked.map(|(request, _)| request)
    }

    /// Une tâche attend une réponse.
    pub fn waiting(&self) -> bool {
        let mut asked = (self.running.values().map(|r| &r.asked))
            .chain(self.controls.values().map(|c| &c.asked));
        asked.any(|asked| !asked.is_empty())
    }

    /// Relit les tâches gardées et cherche l'agent.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        if self.store.is_none()
            && let Some(root) = self.root.clone()
        {
            match outils::store() {
                Ok(store) => {
                    self.records = taches::list(&store, &root);
                    self.store = Some(store);
                    let review: Vec<Record> = self
                        .records
                        .iter()
                        .filter(|r| r.state != State::Running)
                        .cloned()
                        .collect();
                    for record in review {
                        self.read_changes(&record, false, cx);
                    }
                }
                Err(error) => self.error = Some(error.into()),
            }
        }
        self.check(cx);
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        let found =
            cx.background_spawn(async { Kind::ALL.map(|kind| (kind, outils::agent(kind))) });
        self.checking = Some(cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                this.checking = None;
                this.agents = found.into_iter().collect();
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn install(&mut self, cx: &mut Context<Self>) {
        self.installing = true;
        self.error = None;
        let kind = self.kind;
        let done = cx.background_spawn(async move { outils::install_adapter(kind) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |this, cx| {
                this.installing = false;
                if let Err(error) = done {
                    this.error = Some(format!("Installation impossible : {error}").into());
                }
                this.check(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn save_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let token = self.token.read(cx).value();
        self.error = outils::save_token(self.kind, &token).err().map(Into::into);
        // Le jeton ne reste pas dans le champ, même refusé.
        self.token
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.check(cx);
    }

    /// Un jeton expiré ou refusé : on en demande un autre. Une tâche en cours garde le sien.
    fn forget_token(&mut self, cx: &mut Context<Self>) {
        self.error = outils::forget_token(self.kind).err().map(Into::into);
        self.check(cx);
    }

    /// Lance la tâche écrite dans le formulaire. Le projet vient d'être enregistré.
    pub fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = self.prompt.read(cx).value().trim().to_owned();
        let kind = self.kind;
        let (Some(root), Some(store), Some(Ok(agent)), true, true, false) = (
            self.root.clone(),
            self.store.clone(),
            self.agents.get(&kind).cloned(),
            self.trusted,
            self.consents.contains(&kind),
            prompt.is_empty(),
        ) else {
            return;
        };
        let record = self.record(&root, &prompt);
        if let Err(error) = record.save(&store) {
            self.error = Some(format!("Tâche non créée : {error}").into());
            return cx.notify();
        }
        self.selected = Some(record.id.clone());
        self.error = None;
        self.launch(&record, &store, agent, None, cx);
        self.records.insert(0, record);
        self.drop_brief(window, cx);
    }

    /// Renvoie l'agent au travail dans la même copie. `shown` est ce que le journal en garde.
    fn follow(&mut self, id: &str, text: &str, shown: &str, cx: &mut Context<Self>) -> bool {
        let busy = self.running.contains_key(id) || self.controls.contains_key(id);
        // Celui qui a commencé : un autre n'aurait ni sa session, ni votre accord.
        let Some(kind) = self.records.iter().find(|r| r.id == id).map(|r| r.agent) else {
            return false;
        };
        if !matches!(self.agents.get(&kind), Some(Ok(_))) || !self.consents.contains(&kind) {
            let name = kind.name();
            self.error = Some(
                format!("{name} n'est pas prêt : choisissez-le dans « Nouvelle tâche » pour voir ce qui lui manque.").into(),
            );
            cx.notify();
            return false;
        }
        let (Some(store), Some(Ok(agent)), true, true, false) = (
            self.store.clone(),
            self.agents.get(&kind).cloned(),
            self.trusted,
            self.consents.contains(&kind),
            busy || text.trim().is_empty(),
        ) else {
            return false;
        };
        let Some(record) = self.records.iter_mut().find(|r| r.id == id) else {
            return false;
        };
        record.again(shown);
        let record = record.clone();
        self.error = (record.save(&store).err())
            .map(|error| format!("Tâche non enregistrée : {error}").into());
        self.selected = Some(id.to_owned());
        self.unfolded = None;
        self.launch(&record, &store, agent, Some(text), cx);
        cx.notify();
        true
    }

    /// Les remarques de la relecture, gardées avec la tâche jusqu'à leur envoi.
    pub fn keep_remarks(&mut self, id: &str, remarks: Vec<Remark>, cx: &mut Context<Self>) {
        let Some(record) = self.records.iter_mut().find(|r| r.id == id) else {
            return;
        };
        record.remarks = remarks;
        if let Some(store) = &self.store
            && let Err(error) = record.save(store)
        {
            self.error = Some(format!("Remarques non enregistrées : {error}").into());
        }
        cx.notify();
    }

    /// Envoie des changements dans une pull request, et la garde avec la tâche même si la relecture est refermée.
    pub fn publish(
        &mut self,
        id: &str,
        job: Job,
        cx: &mut Context<Self>,
    ) -> Task<Result<Published, String>> {
        let id = id.to_owned();
        let done = cx.background_spawn(async move { job.publish() });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            if let Ok(Published::Done(pull) | Published::Half(pull, _)) = &done {
                this.update(cx, |this, cx| this.keep_pull(&id, pull.clone(), cx))
                    .ok();
            }
            done
        })
    }

    fn keep_pull(&mut self, id: &str, pull: Pull, cx: &mut Context<Self>) {
        let Some(record) = self.records.iter_mut().find(|r| r.id == id) else {
            return;
        };
        record.pull = Some(pull);
        if let Some(store) = &self.store
            && let Err(error) = record.save(store)
        {
            self.error = Some(format!("Pull request non enregistrée : {error}").into());
        }
        self.recount(id, cx);
        cx.notify();
    }

    /// La pull request de la tâche : l'ouvrir, ou finir de la créer.
    fn render_pull(&self, record: &Record, cx: &mut Context<Self>) -> Option<Div> {
        let pull = record.pull.as_ref()?;
        let (id, url) = (record.id.clone(), pull.url.clone());
        let made = url.is_some();
        Some(
            h_flex()
                .gap_3()
                .child(
                    Button::new("atelier-pull")
                        .label(if made {
                            "Ouvrir la pull request"
                        } else {
                            "Finir la pull request"
                        })
                        .small()
                        .outline()
                        .disabled(!made && (record.state == State::Running || self.held(&id)))
                        .on_click(cx.listener(move |this, _, _, cx| match &url {
                            Some(url) => cx.open_url(url),
                            None => this.soon(&id, Then::Review, cx),
                        })),
                )
                .child(Self::note(
                    if made {
                        format!("Branche {}", pull.branch)
                    } else {
                        format!(
                            "La branche {} est envoyée, mais la pull request reste à créer.",
                            pull.branch
                        )
                    },
                    cx,
                )),
        )
    }

    /// Envoie les remarques gardées. Faux si l'agent n'a pas pu repartir : elles restent.
    pub fn send_remarks(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(record) = self.records.iter().find(|r| r.id == id) else {
            return false;
        };
        let remarks = record.remarks.clone();
        let shown: Vec<String> = (remarks.iter())
            .map(|r| format!("{}, ligne {} : {}", r.path, r.line, r.text.trim()))
            .collect();
        let sent = !remarks.is_empty()
            && self.follow(id, &taches::letter(&remarks), &shown.join("\n"), cx);
        if sent {
            self.keep_remarks(id, Vec::new(), cx);
        }
        sent
    }

    fn launch(
        &mut self,
        record: &Record,
        store: &std::path::Path,
        mut agent: Agent,
        next: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let id = record.id.clone();
        agent.hosts.extend(self.opened(record));
        let taches::Live { mut signals, stop } = taches::start(record, store, agent, next);
        let key = id.clone();
        let reading = cx.spawn(async move |this, cx| {
            while let Some(signal) = signals.next().await {
                if this
                    .update(cx, |this, cx| this.receive(&key, signal, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        // Le temps passé se voit avancer, même quand l'agent ne dit rien.
        let ticking = id.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let going = this.update(cx, |this, cx| {
                    cx.notify();
                    this.running.contains_key(&ticking)
                });
                if !going.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
        self.running.insert(
            id,
            Running {
                asked: VecDeque::new(),
                _stop: stop,
                _reading: reading,
            },
        );
    }

    fn receive(&mut self, id: &str, signal: Signal, cx: &mut Context<Self>) {
        let Some(record) = self.records.iter_mut().find(|r| r.id == id) else {
            return;
        };
        match signal {
            Signal::Said(text) => record.say(Line::Said(text)),
            Signal::Refused(host) => record.say(Line::Refused(host)),
            Signal::Session(session) => {
                record.session = Some(session);
                // Tout de suite : si Kiln se ferme en route, l'agent pourra reprendre.
                if let Some(store) = &self.store {
                    record.save(store).ok();
                }
            }
            Signal::Asked { request, reply } => {
                let title = record.title();
                if let Some(running) = self.running.get_mut(id) {
                    running.asked.push_back((request, reply));
                    // Les suivantes attendent leur tour : une seule fois suffit.
                    if running.asked.len() == 1 {
                        self.call(id, &title, cx);
                    }
                }
            }
            Signal::Ended(state) => self.end(id, state, cx),
        }
        cx.notify();
    }

    fn call(&self, id: &str, title: &str, cx: &mut Context<Self>) {
        self.tell(id, format!("« {title} » attend votre accord"), cx);
    }

    fn end(&mut self, id: &str, state: State, cx: &mut Context<Self>) {
        self.running.remove(id);
        let Some(record) = self.records.iter_mut().find(|r| r.id == id) else {
            return;
        };
        record.seconds = taches::now().saturating_sub(record.started);
        record.state = state;
        let record = record.clone();
        // Finie : c'est après les contrôles qu'on le dit.
        let done = record.state == State::Review;
        if !done {
            let said = match &record.state {
                State::Failed(_) => "a échoué",
                _ => "est arrêtée",
            };
            let said = format!("« {} » {said}", record.title());
            self.tell(id, said, cx);
        }
        if let Some(store) = &self.store
            && let Err(error) = record.save(store)
        {
            self.error = Some(format!("Tâche non enregistrée : {error}").into());
        }
        self.read_changes(&record, done, cx);
        cx.notify();
    }

    /// Audit, dépendances et tests sur la copie, avant la relecture.
    fn control(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(record) = self.records.iter().find(|r| r.id == id) else {
            return;
        };
        let (hosts, title) = (self.opened(record), record.title());
        let copy = self.store.as_ref().and_then(|store| record.workcopy(store));
        let (Some(copy), true) = (copy, self.trusted) else {
            return;
        };
        let controles::Checking { mut signals, stop } = controles::start(copy, hosts);
        let key = id.to_owned();
        let reading = cx.spawn(async move |this, cx| {
            while let Some(signal) = signals.next().await {
                let kept = this.update(cx, |this, cx| {
                    match signal {
                        controles::Signal::Step(step) => {
                            if let Some(checking) = this.controls.get_mut(&key) {
                                checking.step = step;
                            }
                        }
                        controles::Signal::Asked { request, reply } => {
                            // Arrêtés entre-temps : lâcher la réponse vaut un refus.
                            if let Some(checking) = this.controls.get_mut(&key)
                                && checking.stop.is_some()
                            {
                                checking.asked.push_back((request, reply));
                                if checking.asked.len() == 1 {
                                    this.call(&key, &title, cx);
                                }
                            }
                        }
                        controles::Signal::Found(checks) => {
                            if let Some(checking) = this.controls.get_mut(&key) {
                                checking.found = true;
                            }
                            this.keep(&key, *checks);
                        }
                        controles::Signal::Done(checks) => this.controlled(&key, *checks, cx),
                    }
                    cx.notify();
                });
                if kept.is_err() {
                    break;
                }
            }
        });
        self.controls.insert(
            id.to_owned(),
            Checking {
                step: "Contrôles".into(),
                asked: VecDeque::new(),
                stop: Some(stop),
                found: false,
                then: None,
                _reading: reading,
            },
        );
        self.unfolded = None;
        cx.notify();
    }

    fn controlled(&mut self, id: &str, checks: Checks, cx: &mut Context<Self>) {
        // La tâche de lecture est celle qui nous appelle : elle finit seule, on ne la coupe pas.
        let then = self.controls.remove(id).and_then(|checking| {
            checking._reading.detach();
            checking.then
        });
        let summary = checks.summary();
        self.keep(id, checks);
        match then {
            Some(Then::Review) => self.review(id, cx),
            Some(Then::Follow(text, shown)) => {
                self.follow(id, &text, &shown, cx);
            }
            None => {
                if let Some(record) = self.records.iter().find(|r| r.id == id) {
                    let said = format!("« {} » est à relire, {summary}", record.title());
                    self.tell(id, said, cx);
                }
            }
        }
    }

    fn keep(&mut self, id: &str, checks: Checks) {
        let Some(record) = self.records.iter_mut().find(|r| r.id == id) else {
            return;
        };
        record.checks = Some(checks);
        if let Some(store) = &self.store
            && let Err(error) = record.save(store)
        {
            self.error = Some(format!("Contrôles non enregistrés : {error}").into());
        }
    }

    /// Fait `then` tout de suite, ou dès que la comparaison en cours, arrêtée ici, a rendu la copie.
    fn soon(&mut self, id: &str, then: Then, cx: &mut Context<Self>) {
        if let Some(checking) = self.controls.get_mut(id) {
            if checking.found {
                checking.stop = None;
                checking.asked.clear();
                checking.then = Some(then);
            }
        } else {
            match then {
                Then::Review => self.review(id, cx),
                Then::Follow(text, shown) => {
                    self.follow(id, &text, &shown, cx);
                }
            }
        }
        cx.notify();
    }

    /// Les tests remettent la copie en ordre à la fin : on n'y touche pas en même temps, sauf à pouvoir les arrêter.
    fn held(&self, id: &str) -> bool {
        self.controls.get(id).is_some_and(|c| !c.found)
    }

    /// Lit ce que l'agent a changé, hors du fil de l'interface. `done` : la tâche vient de finir, on contrôle.
    fn read_changes(&mut self, record: &Record, done: bool, cx: &mut Context<Self>) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let (id, record) = (record.id.clone(), record.clone());
        let read =
            cx.background_spawn(async move { record.workcopy(&store).map(|copy| copy.summary()) });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                if let Some(Ok(changes)) = read {
                    let empty = changes.is_empty();
                    this.changes.insert(id.clone(), changes);
                    if done && !empty {
                        this.control(&id, cx);
                    } else if done {
                        this.tell(&id, "tâche finie, rien à relire".into(), cx);
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Des changements viennent d'être repris ou refusés.
    pub fn recount(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(record) = self.records.iter().find(|r| r.id == id).cloned() {
            self.read_changes(&record, false, cx);
        }
    }

    fn review(&mut self, id: &str, cx: &mut Context<Self>) {
        let record = self.records.iter().find(|r| r.id == id);
        let (Some(record), Some(store)) = (record, &self.store) else {
            return;
        };
        match record.workcopy(store) {
            Some(copy) => cx.emit(AtelierEvent::Review(Box::new(record.clone()), copy)),
            None => {
                self.error = Some("La copie de cette tâche n'existe plus".into());
                cx.notify();
            }
        }
    }

    /// Répond à `shown`, la demande qu'on avait sous les yeux : si une autre a pris sa place entre-temps, rien n'est accordé.
    fn answer(&mut self, id: &str, shown: &Request, reply: Reply, cx: &mut Context<Self>) {
        if self.asked(id) != Some(shown) {
            return;
        }
        let running = self.running.get_mut(id).map(|r| &mut r.asked);
        let asked = running
            .filter(|asked| !asked.is_empty())
            .or_else(|| self.controls.get_mut(id).map(|c| &mut c.asked));
        let Some((request, answer)) = asked.and_then(VecDeque::pop_front) else {
            return;
        };
        let allowed = reply != Reply::No;
        if let Some(record) = self.records.iter_mut().find(|r| r.id == id) {
            if !request.network {
                record.say(Line::Asked(request.title, allowed));
            } else {
                record.say(Line::Address(request.title.clone(), allowed));
                if reply == Reply::Yes {
                    record.hosts.insert(request.title);
                } else if reply == Reply::Project && self.hosts.insert(request.title) {
                    cx.emit(AtelierEvent::Hosts(self.hosts.clone()));
                }
                // Tout de suite : les contrôles, ou une suite après une coupure, en ont besoin.
                if let Some(store) = &self.store {
                    record.save(store).ok();
                }
            }
        }
        answer.send(allowed).ok();
        if let Some(root) = &self.root {
            background::hush(root, id, cx);
        }
        cx.notify();
    }

    /// Arrête : ce qui attendait un accord est refusé, et l'agent s'éteint de son côté.
    fn stop(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.running.contains_key(id) {
            if let Some(root) = &self.root {
                background::hush(root, id, cx);
            }
            self.end(id, State::Stopped, cx);
        }
    }

    fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.confirming.as_deref() != Some(id) {
            self.confirming = Some(id.to_owned());
            return cx.notify();
        }
        self.confirming = None;
        self.controls.remove(id);
        if let (Some(store), Some(ix)) = (&self.store, self.records.iter().position(|r| r.id == id))
        {
            match self.records[ix].remove(store) {
                Ok(()) => {
                    self.records.remove(ix);
                    self.changes.remove(id);
                    self.selected = None;
                }
                Err(error) => self.error = Some(format!("Suppression impossible : {error}").into()),
            }
        }
        cx.notify();
    }

    fn status(&self, record: &Record) -> (String, bool) {
        let asked = self.asked(&record.id).is_some();
        let changes = self.changes.get(&record.id).map_or(0, Vec::len);
        let text = match &record.state {
            _ if asked => "Attend votre accord".to_owned(),
            _ if self.held(&record.id) => "Contrôles en cours".to_owned(),
            State::Running => format!(
                "En cours, {}",
                duration(taches::now().saturating_sub(record.started))
            ),
            State::Review if changes == 0 => "Finie, rien à relire".to_owned(),
            State::Review => format!("À relire, {}", many(changes, "fichier", "fichiers")),
            State::Stopped => "Arrêtée".to_owned(),
            State::Failed(_) => "Échouée".to_owned(),
        };
        (text, asked)
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.records.iter().map(|record| {
            let (status, asked) = self.status(record);
            let id = record.id.clone();
            let chosen = self.selected.as_ref() == Some(&id);
            v_flex()
                .id(SharedString::from(format!("tache-{id}")))
                .role(Role::Button)
                .aria_label(SharedString::from(format!("{}, {status}", record.title())))
                .px_2()
                .py_1p5()
                .rounded(px(7.))
                .cursor_pointer()
                .when(chosen, |d| d.bg(lit(cx)))
                .when(!chosen, |d| d.hover(|d| d.bg(cx.theme().accent)))
                .child(div().text_sm().truncate().child(record.title()))
                .child(
                    div()
                        .text_xs()
                        .text_color(if asked {
                            cx.theme().warning
                        } else {
                            cx.theme().muted_foreground
                        })
                        .child(status),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = Some(id.clone());
                    this.confirming = None;
                    cx.notify();
                }))
        });
        v_flex()
            .flex_shrink_0()
            .w(px(260.))
            .h_full()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                h_flex().px_2().pb_1().child(
                    Button::new("atelier-new")
                        .label("Nouvelle tâche")
                        .icon(icon("plus"))
                        .small()
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.selected = None;
                            cx.notify();
                        })),
                ),
            )
            .child(
                v_flex()
                    .id("atelier-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .gap_0p5()
                    .children(rows),
            )
    }

    fn note(text: impl Into<SharedString>, cx: &App) -> Div {
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(text.into())
    }

    /// Ce qui manque pour lancer un agent, et comment le régler.
    fn render_missing(&self, missing: &[Missing], cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap_3()
            .max_w(px(620.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Avant la première tâche"),
            )
            .children(missing.iter().map(|missing| {
                let row = h_flex().w_full().gap_3().items_start().child(
                    icon("circle-alert")
                        .text_color(cx.theme().warning)
                        .mt(px(2.)),
                );
                match missing {
                    Missing::Enclosure(why) => row.child(Self::note(why.clone(), cx)),
                    Missing::Node => row.child(Self::note(
                        "Node 22 ou plus : installez-le depuis « Outils des langages ».",
                        cx,
                    )),
                    Missing::Claude(None) => {
                        row.child(Self::note("Claude Code n'est pas installé.", cx))
                    }
                    Missing::Claude(Some(version)) => row.child(Self::note(
                        format!("Claude Code {version} est trop ancien : lancez claude update dans un terminal."),
                        cx,
                    )),
                    Missing::Adapter => row
                        .child(Self::note(
                            match self.kind {
                                Kind::Claude => {
                                    "L'adaptateur entre Kiln et Claude Code, environ 80 Mo, téléchargé depuis npm."
                                }
                                Kind::Codex => {
                                    "Codex et son adaptateur pour Kiln, environ 400 à 500 Mo, téléchargés depuis npm."
                                }
                            },
                            cx,
                        ))
                        .child(
                            Button::new("atelier-install")
                                .label(if self.installing {
                                    "Installation…"
                                } else {
                                    "Installer"
                                })
                                .small()
                                .outline()
                                .disabled(self.installing)
                                .on_click(cx.listener(|this, _, _, cx| this.install(cx))),
                        ),
                    Missing::Token => row.child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(Self::note(
                                match self.kind {
                                    Kind::Claude => {
                                        "Un jeton pour Claude Code, qui ne voit pas votre trousseau. Lancez claude setup-token dans un terminal, puis collez le jeton ici. Il reste sur cet ordinateur."
                                    }
                                    Kind::Codex => {
                                        "Une clé d'API OpenAI (sk-…), facturée à l'usage, ou un jeton d'accès de Codex (at-…), réservé à ChatGPT Business et Enterprise. Un abonnement Plus ou Pro ne suffit pas. Collez-la ici : elle reste sur cet ordinateur."
                                    }
                                },
                                cx,
                            ))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(div().w(px(320.)).child(Input::new(&self.token)))
                                    .child(
                                        Button::new("atelier-token")
                                            .label("Enregistrer")
                                            .small()
                                            .outline()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.save_token(window, cx)
                                            })),
                                    ),
                            ),
                    ),
                }
            }))
    }

    fn render_form(&self, cx: &mut Context<Self>) -> Div {
        let kind = self.kind;
        let choice = h_flex()
            .gap_1()
            .children(Kind::ALL.into_iter().enumerate().map(|(ix, other)| {
                Button::new(("atelier-agent", ix))
                    .label(other.name())
                    .small()
                    .ghost()
                    .selected(kind == other)
                    // Un autre s'installe : son résultat serait pris pour celui-ci.
                    .disabled(self.installing)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.choose(other, window, cx)),
                    )
            }));
        let brief = self.render_brief(cx);
        let form = (v_flex().gap_3().max_w(px(620.)))
            .child(choice)
            .children(brief);
        match self.agents.get(&kind) {
            None => {
                let name = kind.name();
                return form.child(Self::note(format!("Recherche de {name}…"), cx));
            }
            Some(Err(missing)) => return form.child(self.render_missing(missing, cx)),
            Some(Ok(_)) => {}
        }
        if !self.consents.contains(&kind) {
            let (name, provider) = (kind.name(), kind.provider());
            return form
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("Envoyer du code de ce projet à {provider} ?")),
                )
                .child(Self::note(
                    format!("{name} lit une copie du projet et en envoie des extraits à {provider} pour travailler. Les fichiers ignorés par Git, comme les .env, ne sont pas dans la copie. Sur Internet, il ne joint qu'{provider} et les dépôts de paquets, et Kiln vous demande pour le reste."),
                    cx,
                ))
                .child(h_flex().child(
                    Button::new("atelier-consent")
                        .label("Accepter pour ce projet")
                        .small()
                        .primary()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(AtelierEvent::Consent(kind))
                        })),
                ));
        }
        form.child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child("Que faut-il faire ?"),
        )
        .child(Textarea::new(&self.prompt).aria_label("Ce que l'agent doit faire"))
        .child(
            h_flex()
                .gap_3()
                .child(
                    Button::new("atelier-start")
                        .label("Confier la tâche")
                        .small()
                        .primary()
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.prompt.read(cx).value().trim().is_empty() {
                                this.error = Some("Écrivez d'abord ce qu'il faut faire".into());
                                return cx.notify();
                            }
                            cx.emit(AtelierEvent::Start);
                        })),
                )
                .child(Self::note(
                    "Dans une copie : vos fichiers ne changent pas.",
                    cx,
                ))
                .child(div().flex_1())
                .child(
                    Button::new("atelier-forget-token")
                        .label("Changer le jeton")
                        .small()
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| this.forget_token(cx))),
                ),
        )
        .children((!self.hosts.is_empty()).then(|| {
            v_flex()
                .gap_1()
                .pt_2()
                .child(Self::note(
                    "Adresses que vous avez autorisées pour ce projet",
                    cx,
                ))
                .children(self.hosts.iter().enumerate().map(|(ix, host)| {
                    let forget = host.clone();
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .child(div().min_w_0().font_family(MONO).child(host.clone()))
                        .child(
                            Button::new(("atelier-forget", ix))
                                .label("Retirer")
                                .xsmall()
                                .ghost()
                                .on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.forget_host(&forget, cx)
                                    }),
                                ),
                        )
                }))
        }))
    }

    /// Une ligne de contrôle : un signe, ce qui est contrôlé, et le résultat.
    fn check_line(good: Option<bool>, what: &str, result: String, cx: &App) -> Div {
        let (glyph, color) = match good {
            Some(true) => ("check", cx.theme().success),
            Some(false) => ("circle-alert", cx.theme().warning),
            None => ("minus", cx.theme().muted_foreground),
        };
        h_flex()
            .gap_2()
            .items_start()
            .text_sm()
            .child(icon(glyph).small().mt(px(2.)).text_color(color))
            .child(div().flex_shrink_0().w(px(110.)).child(what.to_owned()))
            .child(div().min_w_0().flex_1().child(result))
    }

    fn render_run(&self, id: &str, ix: usize, run: &Run, cx: &mut Context<Self>) -> Div {
        let time = duration(run.seconds);
        let (good, result) = match &run.outcome {
            Outcome::Passed => (Some(true), format!("{} : réussis en {time}", run.command)),
            Outcome::Failed(Some(code)) => (
                (!run.innocent()).then_some(false),
                format!("{} : échec, code {code}, en {time}", run.command),
            ),
            Outcome::Failed(None) => (Some(false), format!("{} : interrompue", run.command)),
            Outcome::Missing(program) => (
                Some(false),
                format!("{} : {program} n'est pas installé", run.command),
            ),
            Outcome::TimedOut => (
                Some(false),
                format!("{} : coupée après {time}", run.command),
            ),
            Outcome::Stopped => (None, format!("{} : arrêtée", run.command)),
            Outcome::Blocked(why) => (Some(false), format!("{} : {why}", run.command)),
        };
        let fix = matches!(run.outcome, Outcome::Failed(_)).then(|| {
            let (id, run) = (id.to_owned(), run.clone());
            Button::new(("atelier-fix", ix))
                .label("Faire corriger")
                .xsmall()
                .outline()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let shown = format!("Corriger l'échec de {}", run.command);
                    this.soon(&id, Then::Follow(broken(&run), shown), cx);
                }))
        });
        let key = (id.to_owned(), ix);
        let open = self.unfolded.as_ref() == Some(&key);
        v_flex()
            .gap_1()
            .child(
                Self::check_line(good, "Tests", result, cx)
                    .children(fix)
                    .when(!run.output.is_empty(), |d| {
                        d.child(
                            Button::new(("atelier-output", ix))
                                .label(if open {
                                    "Masquer la sortie"
                                } else {
                                    "Voir la sortie"
                                })
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.unfolded = (!open).then(|| key.clone());
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .children(
                run.blame
                    .as_ref()
                    .map(|blame| Self::render_blame(blame, cx)),
            )
            .when(open, |d| {
                d.child(
                    v_flex()
                        .id(("atelier-log", ix))
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .p_2()
                        .rounded(px(7.))
                        .bg(cx.theme().muted.opacity(0.4))
                        .font_family(MONO)
                        .text_xs()
                        .children(run.output.iter().map(|line| {
                            div().child(if line.is_empty() { " " } else { line }.to_owned())
                        })),
                )
            })
    }

    /// Les tests que la tâche a cassés, et ceux qui échouaient déjà.
    fn render_blame(blame: &Blame, cx: &App) -> Div {
        let (said, kinds) = verdict(blame);
        v_flex()
            .pl(px(24.))
            .gap_1()
            .text_sm()
            .child(said)
            .children((kinds.into_iter()).flat_map(|(kind, names)| {
                let more = names.len().saturating_sub(SHOWN);
                let lines = names.iter().take(SHOWN).map(|name| {
                    let color = if kind == "Cassé" {
                        cx.theme().warning
                    } else {
                        cx.theme().muted_foreground
                    };
                    h_flex()
                        .gap_2()
                        .items_start()
                        .text_xs()
                        .child(
                            div()
                                .flex_shrink_0()
                                .w(px(104.))
                                .text_color(color)
                                .child(kind),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .font_family(MONO)
                                .child(name.clone()),
                        )
                });
                let more = (more > 0).then(|| Self::note(format!("et {more} autres"), cx));
                lines.chain(more).collect::<Vec<_>>()
            }))
    }

    fn render_added(added: &Added, cx: &App) -> Div {
        let version = match &added.before {
            Some(before) => format!("{before} → {}", added.version),
            None => added.version.clone(),
        };
        let origin = match (&added.before, added.direct) {
            (None, true) => "nouvelle",
            (None, false) => "tirée par une autre",
            _ => "version changée",
        };
        v_flex()
            .pl(px(24.))
            .text_sm()
            .child(h_flex().gap_2().child(added.name.clone()).child(Self::note(
                format!("{version}, {}, {origin}", added.ecosystem),
                cx,
            )))
            .children(
                (added.flaws.iter())
                    .map(|flaw| div().text_color(cx.theme().danger).child(flaw.clone())),
            )
    }

    /// Les contrôles : en cours, ou ce qu'ils ont trouvé.
    fn render_checks(&self, record: &Record, cx: &mut Context<Self>) -> Option<Div> {
        let id = record.id.clone();
        let mut progress = None;
        let mut comparing = false;
        if let Some(checking) = self.controls.get(&id) {
            let (id, step) = (id.clone(), &checking.step);
            let step = match &checking.then {
                Some(_) => "Arrêt de la comparaison…".to_owned(),
                None => format!("En cours : {step}"),
            };
            comparing = checking.found;
            progress = Some(
                h_flex().gap_3().child(Self::note(step, cx)).child(
                    Button::new("atelier-stop-checks")
                        .label(if comparing {
                            "Arrêter la comparaison"
                        } else {
                            "Arrêter les contrôles"
                        })
                        .xsmall()
                        .outline()
                        .disabled(checking.stop.is_none())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(checking) = this.controls.get_mut(&id) {
                                checking.stop = None;
                                checking.asked.clear();
                            }
                            cx.notify();
                        })),
                ),
            );
        }
        // Sans rien de trouvé encore, ou avec les résultats d'un contrôle précédent : l'étape seule.
        if progress.is_some() && !comparing {
            return progress;
        }
        let again = |label: &'static str, cx: &mut Context<Self>| {
            Button::new("atelier-check")
                .label(label)
                .xsmall()
                .ghost()
                .on_click(cx.listener(move |this, _, _, cx| this.control(&id, cx)))
        };
        let Some(checks) = &record.checks else {
            return Some(h_flex().child(again("Lancer l'audit et les tests", cx)));
        };
        let more = |count: usize| {
            (count > SHOWN)
                .then(|| Self::note(format!("et {} de plus", count - SHOWN), cx).pl(px(24.)))
        };
        let (alerts, added) = (&checks.alerts, &checks.added);
        let (more_alerts, more_added) = (more(alerts.len()), more(added.len()));
        let flawed = added.iter().filter(|d| !d.flaws.is_empty()).count();
        let audit = Self::check_line(
            checks.error.is_none().then_some(alerts.is_empty()),
            "Audit",
            match (&checks.error, alerts.len()) {
                (Some(error), 0) => format!("Incomplet : {error}"),
                (Some(error), n) => {
                    format!(
                        "{}. Incomplet : {error}",
                        many(n, "nouvelle alerte", "nouvelles alertes")
                    )
                }
                (None, 0) => "Rien de nouveau".to_owned(),
                (None, n) => many(n, "nouvelle alerte", "nouvelles alertes"),
            },
            cx,
        );
        let packages = Self::check_line(
            Some(flawed == 0),
            "Dépendances",
            match (added.len(), flawed) {
                (0, _) => "Aucune ajoutée".to_owned(),
                (n, 0) => many(n, "ajoutée ou changée", "ajoutées ou changées"),
                (n, f) => format!(
                    "{}, dont {} avec des failles connues",
                    many(n, "ajoutée ou changée", "ajoutées ou changées"),
                    f
                ),
            },
            cx,
        );
        let tests = checks.runs.is_empty().then(|| {
            Self::check_line(
                None,
                "Tests",
                "Aucun trouvé à la racine du projet".into(),
                cx,
            )
        });
        let runs: Vec<Div> = (checks.runs.iter().enumerate())
            .map(|(ix, run)| self.render_run(&record.id, ix, run, cx))
            .collect();
        let found = alerts.iter().take(SHOWN).map(|alert| {
            let place = match alert.line {
                0 => alert.path.clone(),
                line => format!("{}:{line}", alert.path),
            };
            v_flex()
                .pl(px(24.))
                .text_sm()
                .child(
                    h_flex()
                        .gap_2()
                        .items_start()
                        .child(
                            div()
                                .text_color(cx.theme().warning)
                                .child(alert.severity.clone()),
                        )
                        .child(div().min_w_0().child(alert.title.clone()))
                        .child(Self::note(place, cx)),
                )
                .child(Self::note(alert.advice.clone(), cx).text_xs())
        });
        Some(
            v_flex()
                .gap_1p5()
                .children(tests)
                .children(runs)
                .child(audit)
                .children(found)
                .children(more_alerts)
                .child(packages)
                .children(added.iter().take(SHOWN).map(|d| Self::render_added(d, cx)))
                .children(more_added)
                .child(match progress {
                    Some(progress) => progress,
                    None => h_flex().child(again("Relancer les contrôles", cx)),
                }),
        )
    }

    fn render_task(&self, record: &Record, cx: &mut Context<Self>) -> Div {
        let id = record.id.clone();
        let running = record.state == State::Running;
        let (status, _) = self.status(record);
        let act = |id: &str| id.to_owned();
        let (stop, remove, review) = (act(&id), act(&id), act(&id));
        // Une demande tirée de GitHub fait des pages : elle repousserait ce que l'agent a fait.
        let long = record.prompt.lines().count() > 4;
        let whole = self.whole.as_ref() == Some(&id);
        let shown = if long && !whole {
            record.prompt.lines().next().unwrap_or_default().to_owned()
        } else {
            record.prompt.clone()
        };
        let head = h_flex()
            .gap_3()
            .items_start()
            .justify_between()
            .child(
                v_flex()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(shown))
                    .when(long, |d| {
                        let id = id.clone();
                        d.child(
                            h_flex().child(
                                Button::new("atelier-unfold")
                                    .label(if whole {
                                        "Réduire la demande"
                                    } else {
                                        "Voir toute la demande"
                                    })
                                    .xsmall()
                                    .ghost()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.whole = (!whole).then(|| id.clone());
                                        cx.notify();
                                    })),
                            ),
                        )
                    })
                    .child(Self::note(
                        if running || record.seconds == 0 || self.controls.contains_key(&id) {
                            format!("{status}, avec {}", record.agent.name())
                        } else {
                            let (name, time) = (record.agent.name(), duration(record.seconds));
                            format!("{status}, en {time}, avec {name}")
                        },
                        cx,
                    )),
            )
            .child(if running {
                Button::new("atelier-stop")
                    .label("Arrêter")
                    .small()
                    .outline()
                    .on_click(cx.listener(move |this, _, _, cx| this.stop(&stop, cx)))
            } else {
                let sure = self.confirming.as_ref() == Some(&remove);
                Button::new("atelier-remove")
                    .label(if sure {
                        "Supprimer la tâche et sa copie"
                    } else {
                        "Supprimer"
                    })
                    .small()
                    .map(|b| if sure { b.danger() } else { b.ghost() })
                    .on_click(cx.listener(move |this, _, _, cx| this.remove(&remove, cx)))
            });
        let request = self.asked(&id).cloned().map(|request| {
            let button = |name, label, reply, cx: &mut Context<Self>| {
                let (id, request) = (id.clone(), request.clone());
                Button::new(name).label(label).small().on_click(
                    cx.listener(move |this, _, _, cx| this.answer(&id, &request, reply, cx)),
                )
            };
            let verb = match request.kind.as_str() {
                _ if request.network && !running => "Les tests veulent joindre cette adresse",
                _ if request.network => "Un programme de la tâche veut joindre cette adresse",
                "execute" => "L'agent veut lancer cette commande",
                "edit" | "delete" | "move" => "L'agent veut modifier un fichier",
                "fetch" => "L'agent veut lire une page sur Internet",
                _ => "L'agent demande votre accord",
            };
            v_flex()
                .gap_2()
                .p_3()
                .rounded(px(10.))
                .border_1()
                .border_color(cx.theme().warning.opacity(0.5))
                .child(div().text_sm().child(verb))
                .child(
                    div()
                        .id("atelier-asked")
                        .max_h(px(200.))
                        .overflow_y_scroll()
                        .font_family(MONO)
                        .text_sm()
                        .child(request.title.clone()),
                )
                // Ce qu'on accorde ne doit pas se cacher sous le bord.
                .children((request.title.lines().count() > 9).then(|| {
                    Self::note(
                        format!(
                            "{} lignes : faites défiler pour tout lire avant d'accepter.",
                            request.title.lines().count()
                        ),
                        cx,
                    )
                    .text_color(cx.theme().warning)
                }))
                .children(request.network.then(|| {
                    Self::note(
                        "Elle pourra recevoir du code du projet : n'autorisez que ce que vous reconnaissez.",
                        cx,
                    )
                }))
                .child(if request.network {
                    h_flex()
                        .gap_2()
                        .child(
                            button("atelier-yes", "Autoriser pour cette tâche", Reply::Yes, cx)
                                .primary(),
                        )
                        .child(
                            button("atelier-project", "Pour tout le projet", Reply::Project, cx)
                                .outline(),
                        )
                        .child(button("atelier-no", "Refuser", Reply::No, cx).outline())
                } else {
                    h_flex()
                        .gap_2()
                        .child(button("atelier-yes", "Autoriser", Reply::Yes, cx).primary())
                        .child(button("atelier-no", "Refuser", Reply::No, cx).outline())
                })
        });
        let failure = match &record.state {
            State::Failed(why) => Some(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(why.clone()),
            ),
            _ => None,
        };
        let changes = self
            .changes
            .get(&id)
            .filter(|changes| !running && !changes.is_empty())
            .map(|changes| {
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                Button::new("atelier-review")
                                    .label("Relire")
                                    .small()
                                    .primary()
                                    .disabled(self.held(&id))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.soon(&review, Then::Review, cx)
                                    })),
                            )
                            .child(Self::note(
                                if record.from.is_some() {
                                    "Dans la copie, pas encore dans la pull request."
                                } else {
                                    "Dans la copie, pas encore dans votre projet."
                                },
                                cx,
                            )),
                    )
                    .children(changes.iter().map(|(path, added, removed)| {
                        let name = path.rsplit('/').next().unwrap_or(path);
                        h_flex()
                            .gap_2()
                            .text_sm()
                            .child(file_badge(name, cx))
                            .child(path.clone())
                            .child(
                                div()
                                    .text_color(cx.theme().success)
                                    .child(format!("+{added}")),
                            )
                            .child(
                                div()
                                    .text_color(cx.theme().danger)
                                    .child(format!("−{removed}")),
                            )
                    }))
            });
        let checks = (!running && self.changes.get(&id).is_some_and(|c| !c.is_empty()))
            .then(|| self.render_checks(record, cx))
            .flatten();
        let pull = self.render_pull(record, cx);
        let journal = record.turns().flatten().map(|line| match line {
            Line::Said(text) => div().text_sm().child(text.trim().to_owned()),
            Line::Sent(text) => v_flex()
                .gap_0p5()
                .p_2()
                .rounded(px(7.))
                .bg(cx.theme().muted.opacity(0.5))
                .text_sm()
                .child(Self::note("Vous avez demandé", cx).text_xs())
                .child(text.clone()),
            Line::Asked(title, allowed) => h_flex()
                .gap_2()
                .items_start()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(
                    icon(if *allowed { "check" } else { "x" })
                        .xsmall()
                        .text_color(if *allowed {
                            cx.theme().success
                        } else {
                            cx.theme().danger
                        }),
                )
                .child(div().min_w_0().font_family(MONO).child(title.clone())),
            Line::Address(host, allowed) => h_flex()
                .gap_2()
                .items_start()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(
                    icon(if *allowed { "check" } else { "x" })
                        .xsmall()
                        .text_color(if *allowed {
                            cx.theme().success
                        } else {
                            cx.theme().danger
                        }),
                )
                .child(if *allowed {
                    "Adresse autorisée"
                } else {
                    "Adresse refusée"
                })
                .child(div().min_w_0().font_family(MONO).child(host.clone())),
            Line::Refused(host) => h_flex()
                .gap_2()
                .items_start()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(icon("x").xsmall().text_color(cx.theme().danger))
                .child("Adresse refusée")
                .child(div().min_w_0().font_family(MONO).child(host.clone())),
        });
        let ready = !running && !self.controls.contains_key(&id);
        let next = ready.then(|| {
            let id = id.clone();
            v_flex()
                .gap_2()
                .max_w(px(620.))
                .child(Self::note(
                    "Demander une suite à l'agent, dans la même copie",
                    cx,
                ))
                .child(Textarea::new(&self.next).aria_label("La suite à demander"))
                .child(
                    h_flex().child(
                        Button::new("atelier-next")
                            .label("Envoyer")
                            .small()
                            .outline()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let text = this.next.read(cx).value().trim().to_owned();
                                if this.follow(&id, &text, &text, cx) {
                                    this.next
                                        .update(cx, |field, cx| field.set_value("", window, cx));
                                }
                            })),
                    ),
                )
        });
        let kept = (ready && !record.remarks.is_empty()).then(|| {
            Self::note(
                format!(
                    "{} : « Relire » pour les envoyer.",
                    many(
                        record.remarks.len(),
                        "remarque pas encore envoyée",
                        "remarques pas encore envoyées"
                    )
                ),
                cx,
            )
        });
        v_flex()
            .gap_4()
            .child(head)
            .children(request)
            .children(failure)
            .children(checks)
            .children(pull)
            .children(changes)
            .children(kept)
            .child(v_flex().gap_2().children(journal))
            .children(next)
    }
}

impl Render for Atelier {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.root.is_none() {
            return empty_state("anvil", "Aucun projet ouvert", "Ouvrez un dossier.", cx)
                .into_any_element();
        }
        if !self.trusted {
            return empty_state(
                "anvil",
                "Projet non approuvé",
                "Un agent lit et lance ce que contient le projet : faites-lui d'abord confiance.",
                cx,
            )
            .into_any_element();
        }
        let shown = self
            .selected
            .as_ref()
            .and_then(|id| self.records.iter().find(|r| &r.id == id))
            .cloned();
        let content = match shown {
            Some(record) => self.render_task(&record, cx),
            None => self.render_form(cx),
        };
        h_flex()
            .size_full()
            .items_start()
            .child(self.render_list(cx))
            .child(
                v_flex()
                    .id("atelier-detail")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .px_4()
                    .pb_3()
                    .gap_3()
                    .children(
                        self.error.clone().map(|error| {
                            div().text_sm().text_color(cx.theme().danger).child(error)
                        }),
                    )
                    .child(content),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Brief, Origin};
    use rsdev_core::atelier::{relecture::demande::Pull, taches::Start};
    use rsdev_core::github::issue::Source;
    // Pas de `super::*` : il ramènerait la macro `test` de GPUI, que `#[test]` appellerait en boucle.
    use super::{
        Agent, Atelier, AtelierEvent, Blame, Checking, Checks, Kind, Line, Outcome, Reply, Request,
        Run, Running, Signal, State, Then, broken, duration, outils, taches, verdict,
    };
    use gpui_kit::TestAppContext;
    use rsdev_core::atelier::echecs::Tests;

    fn execute(title: &str) -> Request {
        Request {
            title: title.into(),
            kind: "execute".into(),
            network: false,
        }
    }

    fn project() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[gpui_kit::test]
    fn nothing_starts_without_trust_and_consent(cx: &mut TestAppContext) {
        let dir = project();
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(Atelier::new);
        view.update_in(cx, |this, window, cx| {
            this.set_project(dir.path().to_owned());
            this.store = Some(dir.path().join("taches"));
            // Un programme absent : la tâche part, et échoue sans rien lancer.
            this.agents.insert(Kind::Codex, Ok(Agent::default()));
            this.set_kind(Kind::Codex);
            this.prompt
                .update(cx, |field, cx| field.set_value("Corrige", window, cx));
            for (trusted, consent) in [(false, false), (true, false), (false, true)] {
                this.set_trusted(trusted);
                // L'accord donné pour un fournisseur ne vaut pas pour l'autre.
                let given = if consent { Kind::Codex } else { Kind::Claude };
                this.set_consents([given].into());
                this.start(window, cx);
                assert!(this.records.is_empty(), "{trusted} {consent}");
            }
            this.set_trusted(true);
            this.set_consents([Kind::Codex].into());
            this.start(window, cx);
            assert_eq!(this.records.len(), 1);
            assert_eq!(this.records[0].agent, Kind::Codex);
            assert!(this.running.contains_key(&this.records[0].id));
            // Retirer la confiance arrête tout.
            this.set_trusted(false);
            assert!(this.running.is_empty());
        });
    }

    #[gpui_kit::test]
    fn a_task_goes_on_with_the_agent_that_began_it(cx: &mut TestAppContext) {
        let dir = project();
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(Atelier::new);
        view.update(cx, |this, cx| {
            this.set_project(dir.path().to_owned());
            this.store = Some(dir.path().join("taches"));
            this.set_trusted(true);
            let mut record = taches::Record::new(dir.path(), "Corrige");
            record.agent = Kind::Codex;
            record.state = State::Review;
            let id = record.id.clone();
            this.records.push(record);
            // Claude Code est prêt et choisi, mais la tâche est à Codex.
            this.agents.insert(Kind::Claude, Ok(Agent::default()));
            this.set_consents(Kind::ALL.into());
            assert!(!this.follow(&id, "encore", "encore", cx));
            assert!(this.error.as_ref().unwrap().contains("Codex"));
            this.agents.insert(Kind::Codex, Ok(Agent::default()));
            this.set_consents([Kind::Claude].into());
            assert!(!this.follow(&id, "encore", "encore", cx));
            // Prêt et accepté : seul le texte manque encore. Rien ne part, un vrai fil survivrait à ce test.
            this.set_consents(Kind::ALL.into());
            this.error = None;
            assert!(!this.follow(&id, " ", " ", cx));
            assert!(this.error.is_none());
        });
    }

    #[gpui_kit::test]
    fn an_issue_fills_the_form_and_stays_with_its_task(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(Atelier::new);
        let brief = |number: u32| Brief {
            origin: Origin::Issue(Source {
                repository: "a/b".into(),
                number,
                title: "Total faux".into(),
            }),
            author: "lea".into(),
            member: false,
            prompt: format!("Traite l'issue #{number}"),
            hidden: true,
            cut: false,
            others: 2,
        };
        view.update_in(cx, |view, window, cx| {
            let text =
                |view: &Atelier, cx: &gpui_kit::App| view.prompt.read(cx).value().to_string();
            view.prompt
                .update(cx, |field, cx| field.set_value("Avec un test", window, cx));
            view.hand(brief(1), window, cx);
            assert_eq!(text(view, cx), "Traite l'issue #1\n\nAvec un test");
            view.hand(brief(2), window, cx);
            assert_eq!(text(view, cx), "Traite l'issue #2", "une issue à la fois");
            let record = view.record(std::path::Path::new("/x"), "Traite");
            assert_eq!(record.issue.unwrap().number, 2);
            view.drop_brief(window, cx);
            assert_eq!(text(view, cx), "");
            let record = view.record(std::path::Path::new("/x"), "Autre chose");
            assert!(
                record.issue.is_none(),
                "la tâche suivante ne cite plus l'issue"
            );
            // Une pull request à corriger : la tâche part de son code, et ses changements y retournent.
            let start = Start {
                number: 3,
                commit: "abc".into(),
            };
            let pull = Pull {
                branch: "remise".into(),
                ..Pull::default()
            };
            let fix = Brief {
                origin: Origin::Pull(pull.clone(), start.clone()),
                ..brief(3)
            };
            view.hand(fix, window, cx);
            let record = view.record(std::path::Path::new("/x"), "Corrige");
            assert_eq!((record.pull, record.from), (Some(pull), Some(start)));
            assert!(record.issue.is_none());
        });
    }

    #[gpui_kit::test]
    fn requests_are_answered_in_order_and_dropped_ones_are_refused(cx: &mut TestAppContext) {
        let dir = project();
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(Atelier::new);
        view.update(cx, |this, cx| {
            this.set_project(dir.path().to_owned());
            this.store = Some(dir.path().join("taches"));
            let record = taches::Record::new(dir.path(), "Corrige");
            let id = record.id.clone();
            this.records.push(record);
            this.running.insert(
                id.clone(),
                Running {
                    asked: Default::default(),
                    _stop: futures::channel::oneshot::channel().0,
                    _reading: gpui_kit::Task::ready(()),
                },
            );
            let mut answers = Vec::new();
            for title in ["un", "deux", "trois"] {
                let (reply, answer) = futures::channel::oneshot::channel();
                let request = execute(title);
                this.receive(&id, Signal::Asked { request, reply }, cx);
                answers.push(answer);
            }
            assert!(this.waiting());
            this.answer(&id, &execute("un"), Reply::Yes, cx);
            // Cliqué sur ce qui n'est plus affiché : rien n'est accordé.
            this.answer(&id, &execute("un"), Reply::Yes, cx);
            this.answer(&id, &execute("deux"), Reply::No, cx);
            assert_eq!(answers[0].try_recv(), Ok(Some(true)));
            assert_eq!(answers[1].try_recv(), Ok(Some(false)));
            assert_eq!(
                this.records[0].journal,
                [
                    Line::Asked("un".into(), true),
                    Line::Asked("deux".into(), false)
                ]
            );
            this.stop(&id, cx);
            // Le troisième, laissé sans réponse, est lâché : l'atelier le prend pour un refus.
            assert!(answers[2].try_recv().is_err() && !this.waiting());
            assert_eq!(this.records[0].state, State::Stopped);
        });
    }

    /// Un agent peut nommer sa commande comme une adresse : seule une demande de Kiln en ouvre une.
    #[gpui_kit::test]
    fn an_address_is_kept_for_the_task_or_the_project(cx: &mut TestAppContext) {
        let dir = project();
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(Atelier::new);
        let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let heard = told.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event: &AtelierEvent, _| {
                if let AtelierEvent::Hosts(hosts) = event {
                    heard.borrow_mut().push(hosts.clone());
                }
            })
            .detach();
        });
        let store = dir.path().join("taches");
        view.update(cx, |this, cx| {
            this.set_project(dir.path().to_owned());
            this.store = Some(store.clone());
            let record = taches::Record::new(dir.path(), "Corrige");
            let id = record.id.clone();
            this.records.push(record);
            // Les contrôles demandent comme l'agent.
            this.controls.insert(
                id.clone(),
                Checking {
                    step: "Tests".into(),
                    asked: Default::default(),
                    stop: None,
                    found: false,
                    then: None,
                    _reading: gpui_kit::Task::ready(()),
                },
            );
            let mut ask = |this: &mut Atelier, request: &Request, reply| {
                let (send, mut answer) = futures::channel::oneshot::channel();
                let asked = &mut this.controls.get_mut(&id).unwrap().asked;
                asked.push_back((request.clone(), send));
                assert_eq!(this.status(&this.records[0]).0, "Attend votre accord");
                this.answer(&id, request, reply, cx);
                answer.try_recv().unwrap()
            };
            let site = |host: &str| Request::network(host.into());
            assert_eq!(ask(this, &execute("faux.fr"), Reply::Yes), Some(true));
            assert_eq!(ask(this, &site("non.fr"), Reply::No), Some(false));
            assert_eq!(ask(this, &site("tache.fr"), Reply::Yes), Some(true));
            assert_eq!(ask(this, &site("projet.fr"), Reply::Project), Some(true));
            assert_eq!(this.opened(&this.records[0]), ["projet.fr", "tache.fr"]);
            let other = taches::Record::new(dir.path(), "Autre");
            assert_eq!(this.opened(&other), ["projet.fr"]);
            let kept = &taches::list(&store, dir.path())[0];
            assert_eq!(kept.hosts, ["tache.fr".to_owned()].into());
            this.forget_host("projet.fr", cx);
            assert!(this.opened(&other).is_empty());
        });
        let told: Vec<usize> = told.borrow().iter().map(|hosts| hosts.len()).collect();
        assert_eq!(told, [1, 0]);
    }

    #[gpui_kit::test]
    fn checks_are_kept_with_their_task(cx: &mut TestAppContext) {
        let dir = project();
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(Atelier::new);
        let store = dir.path().join("taches");
        view.update(cx, |this, cx| {
            this.set_project(dir.path().to_owned());
            this.store = Some(store.clone());
            let mut record = taches::Record::new(dir.path(), "Corrige");
            record.state = State::Review;
            let id = record.id.clone();
            this.records.push(record);
            this.controls.insert(
                id.clone(),
                Checking {
                    step: "Audit".into(),
                    asked: Default::default(),
                    stop: None,
                    found: false,
                    then: None,
                    _reading: gpui_kit::Task::ready(()),
                },
            );
            assert_eq!(this.status(&this.records[0]).0, "Contrôles en cours");
            let checks = Checks {
                error: Some("hors ligne".into()),
                ..Checks::default()
            };
            this.controlled(&id, checks.clone(), cx);
            assert!(this.controls.is_empty());
            assert_eq!(taches::list(&store, dir.path())[0].checks, Some(checks));
        });
    }

    #[test]
    fn the_agent_is_told_what_it_broke() {
        let mut run = Run {
            command: "npm run test".into(),
            outcome: Outcome::Failed(Some(1)),
            seconds: 1,
            output: vec!["fin".into()],
            blame: None,
        };
        assert!(!broken(&run).contains("tests"));
        let tests = |broken: &[&str], already: &[&str], idle: &[&str]| {
            let own = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
            Blame::Tests(Tests {
                broken: own(broken),
                already: own(already),
                idle: own(idle),
                ..Tests::default()
            })
        };
        run.blame = Some(tests(&["un"], &["vieux"], &[]));
        let asked = broken(&run);
        assert!(asked.contains("viennent de tes changements :\n- un\n"));
        assert!(asked.contains("laisse-les de côté :\n- vieux\n") && asked.ends_with("    fin"));
        // S'il ne reste qu'eux, c'est bien eux qu'on demande de corriger.
        run.blame = Some(tests(&[], &["vieux"], &[]));
        assert!(!broken(&run).contains("de côté"));

        let said = |blame: &Blame| verdict(blame).0;
        assert_eq!(
            said(&tests(&["a", "b"], &["c"], &[])),
            "2 tests cassés par la tâche, 1 test échouait déjà"
        );
        assert!(said(&tests(&[], &[], &["a"])).starts_with("1 test ne tournait pas au départ"));
        assert_eq!(
            said(&tests(&["compilation : a"], &[], &[])),
            "1 échec dû à la tâche"
        );
        assert!(said(&Blame::Broken).starts_with("Cassé par la tâche"));
        assert!(said(&Blame::Unclear("x".into())).ends_with("pas : x."));
    }

    /// Dès que les tests sont finis, on n'attend plus la comparaison : un geste l'arrête, et se fait ensuite.
    #[gpui_kit::test]
    fn the_comparison_never_holds_the_user(cx: &mut TestAppContext) {
        let dir = project();
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(Atelier::new);
        let opened = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = opened.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event, _| {
                if matches!(event, AtelierEvent::Review(..)) {
                    seen.set(seen.get() + 1);
                }
            })
            .detach();
        });
        let store = dir.path().join("taches");
        view.update(cx, |this, cx| {
            this.set_project(dir.path().to_owned());
            this.store = Some(store.clone());
            let mut record = taches::Record::new(dir.path(), "Corrige");
            record.state = State::Review;
            let id = record.id.clone();
            record.save(&store).unwrap();
            std::fs::create_dir_all(store.join(&id).join("travail/suivi.git")).unwrap();
            this.records.push(record);
            let (stop, mut stopped) = futures::channel::oneshot::channel();
            this.controls.insert(
                id.clone(),
                Checking {
                    step: "Tests".into(),
                    asked: Default::default(),
                    stop: Some(stop),
                    found: false,
                    then: None,
                    _reading: gpui_kit::Task::ready(()),
                },
            );
            // Pendant les tests, la relecture attend.
            this.soon(&id, Then::Review, cx);
            assert!(this.held(&id) && stopped.try_recv() == Ok(None));
            this.controls.get_mut(&id).unwrap().found = true;
            assert!(!this.held(&id));
            this.soon(&id, Then::Review, cx);
            assert!(stopped.try_recv().is_err(), "la comparaison est arrêtée");
            this.controlled(&id, Checks::default(), cx);
            assert!(this.controls.is_empty());
        });
        cx.run_until_parked();
        assert_eq!(opened.get(), 1);
    }

    #[test]
    fn durations_are_short() {
        assert_eq!([59, 60, 3725].map(duration), ["59 s", "1 min", "1 h 02"]);
        assert_ne!(
            outils::token_file(Kind::Claude),
            outils::token_file(Kind::Codex)
        );
    }
}
