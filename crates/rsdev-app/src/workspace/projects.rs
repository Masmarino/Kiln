//! Ce qu'un projet demande à sa fenêtre : onglets et ouverture d'autres dossiers.

use super::*;
use crate::background;
use rsdev_core::atelier::relecture::demande::Published;

/// Un projet ouvert, tel que son onglet le montre.
#[derive(Clone)]
pub struct ProjectTab {
    pub name: SharedString,
    pub path: SharedString,
}

impl ProjectTab {
    pub fn new(root: Option<&Path>) -> Self {
        // Un dossier distant porte le nom du serveur et de son dossier, pas celui de son miroir.
        let remote = root.and_then(rsdev_core::remote::load).map(|r| {
            let folder = r
                .path
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or_default();
            format!("{} : {folder}", r.host)
        });
        let name = remote.unwrap_or_else(|| {
            root.and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Nouveau projet".into())
        });
        Self {
            name: name.into(),
            path: root
                .map(|r| r.display().to_string())
                .unwrap_or_default()
                .into(),
        }
    }

    /// Deux lettres pour la pastille.
    pub fn initials(&self) -> String {
        self.name
            .chars()
            .filter(|c| c.is_alphanumeric())
            .take(2)
            .collect::<String>()
            .to_uppercase()
    }

    /// La couleur de la pastille : toujours la même pour un même nom.
    pub fn color(&self) -> Hsla {
        const COLORS: [u32; 7] = [
            0x3574F0, 0x2E9E6B, 0xC9752E, 0x9355C9, 0xC94F6D, 0x1F93A8, 0x8A8F2A,
        ];
        let hash = self
            .name
            .bytes()
            .fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b.into()));
        rgb(COLORS[hash % COLORS.len()]).into()
    }
}

pub enum WorkspaceEvent {
    OpenTab(PathBuf),
    OpenWindow(PathBuf),
    Activate(usize),
    /// Projet suivant (1) ou précédent (-1).
    Cycle(isize),
    Close(usize),
    /// Le dossier du projet a changé.
    Renamed,
}

impl EventEmitter<WorkspaceEvent> for Workspace {}

/// Où ouvrir un dossier quand la fenêtre a déjà un projet.
const CHOICES: [&str; 4] = [
    "Nouvel onglet",
    "Nouvelle fenêtre",
    "Cette fenêtre",
    "Annuler",
];

impl Workspace {
    pub(crate) fn set_projects(
        &mut self,
        tabs: Vec<ProjectTab>,
        active: usize,
        cx: &mut Context<Self>,
    ) {
        self.projects = (tabs, active);
        cx.notify();
    }

    /// Reprend le clavier quand l'onglet du projet revient devant.
    pub(crate) fn focus_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            self.focus.focus(window, cx);
        } else {
            self.focus_editor(window, cx);
        }
        self.refresh_from_disk(window, cx);
    }

    pub(super) fn open_folder(
        &mut self,
        _: &OpenFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| this.place(path, window, cx))
                .ok();
        })
        .detach();
    }

    /// Ouvre `path` ici si la place est libre, sinon demande où.
    pub(super) fn place(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.root.is_none() {
            return self.set_root(path, window, cx);
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let answer = window.prompt(
            PromptLevel::Info,
            &format!("Où ouvrir « {name} » ?"),
            None,
            &CHOICES,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Ok(choice) = answer.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| match choice {
                0 => cx.emit(WorkspaceEvent::OpenTab(path)),
                1 => cx.emit(WorkspaceEvent::OpenWindow(path)),
                2 => this.set_root(path, window, cx),
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    /// Les dossiers des projets de la fenêtre.
    pub(super) fn project_roots(&self) -> Vec<PathBuf> {
        let tabs = &self.projects.0;
        match tabs.is_empty() {
            // Avant que la fenêtre ait nommé ses onglets (tests), seul ce projet est connu.
            true => self.root.iter().cloned().collect(),
            false => tabs
                .iter()
                .filter(|t| !t.path.is_empty())
                .map(|t| PathBuf::from(t.path.as_ref()))
                .collect(),
        }
    }

    pub(super) fn show_repositories(&mut self, cx: &mut Context<Self>) {
        if self.panel == Some(Panel::Repositories) {
            self.panel = None;
            return cx.notify();
        }
        self.commit = None;
        self.review = None;
        self.panel = Some(Panel::Repositories);
        let roots = self.project_roots();
        self.repositories
            .update(cx, |view, cx| view.refresh(roots, cx));
        cx.notify();
    }

    /// Clone à côté du projet ouvert, puis ouvre le résultat dans un onglet.
    pub(super) fn clone_repository(&mut self, url: &str, cx: &mut Context<Self>) {
        let Some(parent) = self.root.as_ref().and_then(|r| r.parent()) else {
            return self.report("Ouvrez d'abord un dossier : le clone se place à côté", cx);
        };
        match git::clone_task(url, parent) {
            Ok((task, target)) => {
                self.cloning = Some(target);
                self.launch_task(task, cx);
            }
            Err(error) => self.report(format!("Clonage : {error}"), cx),
        }
    }

    /// Un clonage qui a échoué ne laisse pas de dépôt : rien ne s'ouvre.
    pub(super) fn open_clone(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.cloning.take_if(|t| t.join(".git").is_dir()) {
            self.open_repository(target, cx);
        }
    }

    pub(super) fn show_docker(&mut self, cx: &mut Context<Self>) {
        if self.panel == Some(Panel::Docker) {
            self.panel = None;
            return cx.notify();
        }
        self.commit = None;
        self.review = None;
        self.panel = Some(Panel::Docker);
        let root = self.root.clone();
        self.docker.update(cx, |view, cx| view.refresh(root, cx));
        cx.notify();
    }

    pub(super) fn show_kube(&mut self, cx: &mut Context<Self>) {
        if self.panel == Some(Panel::Kube) {
            self.panel = None;
            return cx.notify();
        }
        self.commit = None;
        self.review = None;
        self.panel = Some(Panel::Kube);
        self.kube.update(cx, |view, cx| view.refresh(cx));
        cx.notify();
    }

    pub(super) fn show_atelier(&mut self, cx: &mut Context<Self>) {
        if self.panel == Some(Panel::Atelier) {
            self.panel = None;
            return cx.notify();
        }
        self.commit = None;
        self.review = None;
        self.panel = Some(Panel::Atelier);
        // Les réglages ne sont lus qu'après l'ouverture du projet : l'accord se relit ici.
        let consents = (self.root.as_ref())
            .map(|root| self.state.atelier_consents(root))
            .unwrap_or_default();
        let kind = (self.root.as_ref()).and_then(|root| self.state.atelier_agents.get(root));
        let kind = kind.copied().unwrap_or_default();
        let hosts = (self.root.as_ref()).and_then(|root| self.state.atelier_hosts.get(root));
        let hosts = hosts.cloned().unwrap_or_default();
        self.atelier.update(cx, |view, cx| {
            view.set_consents(consents);
            view.set_kind(kind);
            view.set_hosts(hosts);
            view.open(cx);
        });
        cx.notify();
    }

    /// L'atelier de `root` : celui qui y travaillait encore, ou un neuf. Une tâche du projet quitté continue.
    pub(super) fn place_atelier(
        &mut self,
        root: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trusted = self.trusted;
        let left = background::keep(&self.atelier, cx);
        let resumed = background::resume(root, cx);
        let kept = resumed.is_some();
        if let Some(atelier) = resumed {
            atelier.update(cx, |atelier, cx| atelier.adopt(window, cx));
            self.atelier = atelier;
        } else if left {
            self.atelier = cx.new(|cx| Atelier::new(window, cx));
        }
        if kept || left {
            self._atelier_events = cx.subscribe_in(&self.atelier, window, Self::on_atelier);
        }
        // Au lancement, la confiance n'est pas encore lue : `use_store` la dira.
        let known = self.store.is_some();
        self.atelier.update(cx, |atelier, _| {
            if !kept {
                atelier.set_project(root.to_owned());
            }
            if known || !kept {
                atelier.set_trusted(trusted);
            }
        });
    }

    /// Montre une tâche dont une notification parlait.
    pub(crate) fn show_task(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.panel != Some(Panel::Atelier) {
            self.show_atelier(cx);
        }
        self.atelier
            .update(cx, |atelier, cx| atelier.select(id, cx));
    }

    pub(super) fn on_atelier(
        &mut self,
        _: &Entity<Atelier>,
        event: &AtelierEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            AtelierEvent::Start => {
                // L'agent part de ce qui est sur le disque : le travail en cours doit y être.
                if self.save_all(cx) {
                    self.atelier.update(cx, |view, cx| view.start(window, cx));
                }
            }
            AtelierEvent::Consent(kind) => {
                if let Some(root) = self.root.clone() {
                    self.state.allow_atelier(&root, *kind);
                    self.persist(cx);
                    let consents = self.state.atelier_consents(&root);
                    self.atelier.update(cx, |view, cx| {
                        view.set_consents(consents);
                        cx.notify();
                    });
                }
            }
            AtelierEvent::Choose(kind) => {
                if let Some(root) = self.root.clone() {
                    self.state.atelier_agents.insert(root, *kind);
                    self.persist(cx);
                }
            }
            AtelierEvent::Hosts(hosts) => {
                if let Some(root) = self.root.clone() {
                    if hosts.is_empty() {
                        self.state.atelier_hosts.remove(&root);
                    } else {
                        self.state.atelier_hosts.insert(root, hosts.clone());
                    }
                    self.persist(cx);
                }
            }
            AtelierEvent::Review(record, copy) => {
                self.show_review(record, copy.clone(), window, cx)
            }
        }
    }

    /// Montre les changements d'une tâche, à reprendre ou à refuser.
    fn show_review(
        &mut self,
        record: &rsdev_core::atelier::taches::Record,
        copy: rsdev_core::atelier::Workcopy,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let view = cx.new(|cx| ReviewView::new(copy, record, cx));
        let id = record.id.clone();
        let subscription = cx.subscribe_in(&view, window, move |this, view, event, window, cx| {
            match event {
                ReviewEvent::Take(pick) => {
                    // La fusion part du disque : le travail en cours doit y être.
                    if this.save_all(cx) {
                        view.update(cx, |view, cx| view.take(pick.clone(), cx));
                    }
                }
                ReviewEvent::Written(files) => {
                    for file in files {
                        for text in file.texts().into_iter().flatten() {
                            this.keep_version(&root.join(&file.path), text, cx);
                        }
                    }
                    this.refresh_from_disk(window, cx);
                }
                ReviewEvent::Changed => this
                    .atelier
                    .update(cx, |atelier, cx| atelier.recount(&id, cx)),
                ReviewEvent::Open(path) => {
                    this.open_file(root.join(path), window, cx);
                    this.report(
                        "Gardez une version pour chaque conflit, puis enregistrez",
                        cx,
                    );
                }
                ReviewEvent::Remarks(remarks) => this.atelier.update(cx, |atelier, cx| {
                    atelier.keep_remarks(&id, remarks.clone(), cx)
                }),
                ReviewEvent::Send => {
                    if this.atelier.update(cx, |atelier, cx| atelier.send_remarks(&id, cx)) {
                        this.review = None;
                        this.panel = Some(Panel::Atelier);
                        this.focus_editor(window, cx);
                        cx.notify();
                    } else {
                        this.report("L'agent ne peut pas repartir : ouvrez l'Atelier pour voir ce qui manque", cx);
                    }
                }
                ReviewEvent::Publish(job) => {
                    // L'atelier s'en charge : la relecture peut se fermer avant la fin.
                    let done = (this.atelier)
                        .update(cx, |atelier, cx| atelier.publish(&id, (**job).clone(), cx));
                    let view = view.downgrade();
                    cx.spawn_in(window, async move |this, cx| {
                        let done = done.await;
                        let error = match &done {
                            Ok(Published::Done(_)) => None,
                            Ok(Published::Half(_, error)) | Err(error) => Some(error.clone()),
                            Ok(Published::Clash(_)) => {
                                Some("rien n'est parti, GitHub a changé au même endroit".into())
                            }
                        };
                        let told = view.update_in(cx, |view, window, cx| {
                            view.published(done, window, cx)
                        });
                        if told.is_err() && let Some(error) = error {
                            this.update(cx, |this, cx| {
                                this.report(format!("Pull request : {error}"), cx)
                            })
                            .ok();
                        }
                    })
                    .detach();
                }
                ReviewEvent::Failed(error) => {
                    let line = error.lines().next().unwrap_or_default();
                    this.report(format!("Atelier : {line}"), cx);
                }
                ReviewEvent::Close => {
                    this.review = None;
                    this.focus_editor(window, cx);
                    cx.notify();
                }
            }
        });
        self.commit = None;
        self.review = Some((view.into(), subscription));
        cx.notify();
    }

    /// Remplit le formulaire de l'atelier avec une demande tirée de GitHub.
    pub(super) fn hand_brief(
        &mut self,
        brief: &rsdev_core::github::issue::Brief,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panel != Some(Panel::Atelier) {
            self.show_atelier(cx);
        }
        self.review = None;
        let brief = brief.clone();
        self.atelier
            .update(cx, |atelier, cx| atelier.hand(brief, window, cx));
    }

    /// Relit une pull request à la place de l'éditeur. La branche et les fichiers ne bougent pas.
    pub(super) fn show_pull(
        &mut self,
        pull: &rsdev_core::github::Pull,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let (url, number) = (pull.url.clone(), pull.number);
        let view = cx.new(|cx| {
            let mut view = PullView::new(root, url, number, window, cx);
            view.load(window, cx);
            view
        });
        let subscription =
            cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
                PullEvent::Sent(number) => {
                    this.report(
                        format!("Votre avis sur la pull request #{number} est envoyé"),
                        cx,
                    );
                    let root = this.root.clone();
                    this.github.update(cx, |view, cx| view.refresh(root, cx));
                }
                PullEvent::Failed(error) => {
                    let line = error.lines().next().unwrap_or_default();
                    this.report(format!("Avis : {line}"), cx);
                }
                PullEvent::Hand(brief) => this.hand_brief(brief, window, cx),
                PullEvent::Close => {
                    this.review = None;
                    this.focus_editor(window, cx);
                    cx.notify();
                }
            });
        self.commit = None;
        self.review = Some((view.into(), subscription));
        cx.notify();
    }

    pub(super) fn show_github(&mut self, cx: &mut Context<Self>) {
        if self.panel == Some(Panel::Github) {
            self.panel = None;
            return cx.notify();
        }
        self.commit = None;
        self.review = None;
        self.panel = Some(Panel::Github);
        let root = self.root.clone();
        self.github.update(cx, |view, cx| view.refresh(root, cx));
        cx.notify();
    }

    pub(super) fn open_repository(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if Some(&path) != self.root.as_ref() {
            cx.emit(WorkspaceEvent::OpenTab(path));
        }
    }

    /// Le « + » de la barre de titre : un dossier de plus, en onglet.
    pub(super) fn add_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                for path in paths {
                    // Un onglet encore vide reçoit le premier dossier.
                    match this.root {
                        None => this.set_root(path, window, cx),
                        Some(_) => cx.emit(WorkspaceEvent::OpenTab(path)),
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn new_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            this.update(cx, |_, cx| {
                for path in paths {
                    cx.emit(WorkspaceEvent::OpenWindow(path));
                }
            })
            .ok();
        })
        .detach();
    }
}
