//! La fenêtre et ses projets : chacun a son onglet, comme dans WebStorm. Un dossier s'ouvre
//! dans un nouvel onglet, dans une nouvelle fenêtre ou à la place du projet affiché.

use std::path::{Path, PathBuf};

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use rsdev_core::state::State;

use crate::{
    background,
    workspace::{ProjectTab, Workspace, WorkspaceEvent},
};

#[derive(Default)]
struct Frames(Vec<WeakEntity<Frame>>);

impl Global for Frames {}

/// Tous les projets ouverts, toutes fenêtres confondues.
pub fn workspaces(cx: &App) -> Vec<Entity<Workspace>> {
    cx.try_global::<Frames>()
        .map(|frames| {
            frames
                .0
                .iter()
                .filter_map(WeakEntity::upgrade)
                .flat_map(|frame| {
                    let projects = &frame.read(cx).projects;
                    projects.iter().map(|(w, _)| w.clone()).collect::<Vec<_>>()
                })
                .collect()
        })
        .unwrap_or_default()
}

fn frames(cx: &App) -> Vec<Entity<Frame>> {
    let frames = cx.try_global::<Frames>().map(|frames| &frames.0);
    frames
        .into_iter()
        .flatten()
        .filter_map(WeakEntity::upgrade)
        .collect()
}

pub fn name(root: &Path) -> String {
    let name = root.file_name().unwrap_or(root.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Des réglages sont venus du dossier commun : chaque projet ouvert les prend.
pub fn settings_arrived(shortcuts: bool, cx: &mut App) {
    for frame in frames(cx) {
        let (window, projects) = {
            let frame = frame.read(cx);
            let projects: Vec<_> = frame.projects.iter().map(|(w, _)| w.clone()).collect();
            (frame.window, projects)
        };
        window
            .update(cx, |_, window, cx| {
                for workspace in projects {
                    workspace.update(cx, |w, cx| w.settings_arrived(shortcuts, window, cx));
                }
            })
            .ok();
    }
}

/// Dit `message` dans chaque fenêtre.
pub fn announce(message: &str, cx: &mut App) {
    for frame in frames(cx) {
        let active = frame.read(cx).active();
        active.update(cx, |w, cx| w.report(message.to_owned(), cx));
    }
}

/// Dit dans chaque fenêtre où en est une tâche de `root`. Vrai si on a ce projet sous les yeux.
pub fn report(root: &Path, said: &str, cx: &mut App) -> bool {
    let front = cx.active_window();
    let mut seen = false;
    for frame in frames(cx) {
        let (active, window) = (frame.read(cx).active(), frame.read(cx).window);
        let here = active.read(cx).root() == Some(root);
        seen |= here && front == Some(window);
        let message = if here {
            format!("Atelier : {said}")
        } else {
            format!("Atelier, {} : {said}", name(root))
        };
        active.update(cx, |w, cx| w.report(message, cx));
    }
    seen
}

/// Montre une tâche : dans l'onglet de son projet, rouvert s'il le faut.
pub fn show_task(root: PathBuf, id: String, cx: &mut App) {
    cx.activate(true);
    let open = frames(cx);
    let holds = |frame: &&Entity<Frame>| frame.read(cx).position(&root, cx).is_some();
    let Some(frame) = open.iter().find(holds).or(open.first()).cloned() else {
        return;
    };
    let window = frame.read(cx).window;
    window
        .update(cx, |_, window, cx| {
            window.activate_window();
            frame.update(cx, |frame, cx| {
                frame.add(Some(root.clone()), window, cx);
                let shown = frame.active();
                if shown.read(cx).root() == Some(&root) {
                    shown.update(cx, |w, cx| w.show_task(&id, cx));
                }
            });
        })
        .ok();
}

pub struct Frame {
    window: AnyWindowHandle,
    projects: Vec<(Entity<Workspace>, Subscription)>,
    active: usize,
    store: Option<PathBuf>,
}

pub fn open_window(
    root: Option<PathBuf>,
    store: Option<PathBuf>,
    #[cfg_attr(not(feature = "capture"), allow(unused))] script: Option<String>,
    cx: &mut App,
) {
    open_tabs(root.into_iter().collect(), 0, store, script, cx);
}

/// Une fenêtre avec un onglet par dossier de `roots`, `active` devant.
pub fn open_tabs(
    roots: Vec<PathBuf>,
    active: usize,
    store: Option<PathBuf>,
    #[cfg_attr(not(feature = "capture"), allow(unused))] script: Option<String>,
    cx: &mut App,
) {
    let count = cx
        .try_global::<Frames>()
        .map_or(0, |f| f.0.iter().filter(|w| w.upgrade().is_some()).count());
    let mut bounds = WindowBounds::centered(None, size(px(1440.), px(900.)), cx);
    // Chaque fenêtre est décalée de la précédente, pour ne pas la masquer.
    if let WindowBounds::Windowed(rect) = &mut bounds {
        let shift = px(28. * count as f32);
        rect.origin.x += shift;
        rect.origin.y += shift;
    }
    let options = WindowOptions {
        // La barre dessine tout elle-même, mais le système garde le titre pour la barre des tâches, Alt+Tab et les lecteurs d'écran.
        titlebar: Some(TitlebarOptions {
            title: Some("Kiln".into()),
            ..TitleBar::title_bar_options()
        }),
        window_bounds: Some(bounds),
        // Sous Linux, relie la fenêtre à son lanceur (`com.skolln.Kiln.desktop`), donc à son icône.
        app_id: Some("com.skolln.Kiln".into()),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        let frame = cx.new(|cx| {
            let mut roots = roots.into_iter();
            let mut frame = Frame::new(roots.next(), store, window, cx);
            for root in roots {
                frame.add(Some(root), window, cx);
            }
            frame.activate(active, window, cx);
            frame
        });
        #[cfg(feature = "capture")]
        if let Some(script) = script {
            crate::demo::start(script, frame.clone(), window, cx);
        } else if count == 0 {
            // Au lancement : les outils manquants la première fois, puis les mises à jour.
            let workspace = frame.read(cx).active();
            workspace.update(cx, |workspace, cx| workspace.started(cx));
        }
        frame
    })
    .detach_and_log_err(cx);
}

impl Frame {
    pub fn new(
        root: Option<PathBuf>,
        store: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let frames = &mut cx.default_global::<Frames>().0;
        frames.retain(|f| f.upgrade().is_some());
        let weak = cx.weak_entity();
        cx.global_mut::<Frames>().0.push(weak.clone());
        window.on_window_should_close(cx, move |_, cx| {
            weak.update(cx, |this, cx| this.confirm_close(cx))
                .unwrap_or(true)
        });
        let mut this = Self {
            window: window.window_handle(),
            projects: Vec::new(),
            active: 0,
            store,
        };
        this.add(root, window, cx);
        this
    }

    pub fn active(&self) -> Entity<Workspace> {
        self.projects[self.active].0.clone()
    }

    /// Fermer la fenêtre ne doit perdre le travail d'aucun de ses projets.
    fn confirm_close(&mut self, cx: &mut Context<Self>) -> bool {
        let mut ready = true;
        for (workspace, _) in &self.projects {
            ready &= workspace.update(cx, |w, cx| w.confirm_quit(cx));
        }
        // La dernière fenêtre ferme Kiln, donc ses tâches ; après une autre, elles continuent.
        if frames(cx).len() < 2 {
            if let Some(warning) = background::warning("fermez de nouveau", cx) {
                self.active().update(cx, |w, cx| w.warn(warning, ready, cx));
                return false;
            }
        } else if ready {
            for (workspace, _) in &self.projects {
                workspace.update(cx, |w, cx| w.leave(cx));
            }
        }
        ready
    }

    /// Ouvre `root` dans un nouvel onglet, ou montre l'onglet qui l'a déjà.
    pub fn add(&mut self, root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let canonical = root
            .as_deref()
            .and_then(|r| rsdev_core::platform::canonical(r).ok());
        if let Some(ix) = canonical.as_deref().and_then(|r| self.position(r, cx)) {
            return self.activate(ix, window, cx);
        }
        let workspace = cx.new(|cx| Workspace::new(root, window, cx));
        if let Some(store) = self.store.clone() {
            workspace.update(cx, |w, cx| w.use_store(store, window, cx));
        }
        let subscription = cx.subscribe_in(&workspace, window, Self::on_event);
        self.projects.push((workspace, subscription));
        self.activate(self.projects.len() - 1, window, cx);
    }

    fn position(&self, root: &Path, cx: &App) -> Option<usize> {
        self.projects
            .iter()
            .position(|(w, _)| w.read(cx).root() == Some(root))
    }

    fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = ix.min(self.projects.len() - 1);
        self.label(cx);
        self.active()
            .update(cx, |w, cx| w.focus_project(window, cx));
        cx.notify();
    }

    /// Donne à chaque projet les onglets à dessiner, et retient ce qui est ouvert.
    fn label(&self, cx: &mut Context<Self>) {
        let tabs: Vec<ProjectTab> = self
            .projects
            .iter()
            .map(|(w, _)| ProjectTab::new(w.read(cx).root()))
            .collect();
        for (workspace, _) in &self.projects {
            workspace.update(cx, |w, cx| w.set_projects(tabs.clone(), self.active, cx));
        }
        self.remember(cx);
    }

    fn remember(&self, cx: &mut Context<Self>) {
        let Some(store) = &self.store else {
            return;
        };
        let roots = |frame: &Frame, cx: &App| -> Vec<PathBuf> {
            frame
                .projects
                .iter()
                .filter_map(|(w, _)| w.read(cx).root().map(Path::to_path_buf))
                .collect()
        };
        let mut open = roots(self, cx);
        let active = self.projects[self.active].0.read(cx).root();
        let open_active = open
            .iter()
            .position(|p| Some(p.as_path()) == active)
            .unwrap_or(0);
        // Les projets des autres fenêtres reviendront aussi.
        let this = cx.entity().entity_id();
        for frame in cx.global::<Frames>().0.clone() {
            if let Some(frame) = frame.upgrade().filter(|f| f.entity_id() != this) {
                open.extend(roots(frame.read(cx), cx));
            }
        }
        if open.is_empty() {
            return;
        }
        let mut state = State::load(store);
        (state.open, state.open_active) = (open, open_active);
        // La mémoire des projets rouverts n'est qu'un confort : `persist` signale déjà un échec.
        state.save(store).ok();
    }

    fn close(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.projects.len() < 2 || ix >= self.projects.len() {
            return;
        }
        let workspace = self.projects[ix].0.clone();
        if !workspace.update(cx, |w, cx| w.confirm_quit(cx)) {
            return self.activate(ix, window, cx);
        }
        workspace.update(cx, |w, cx| w.leave(cx));
        drop(self.projects.remove(ix));
        let active = self.active - usize::from(ix < self.active);
        self.activate(active, window, cx);
    }

    fn on_event(
        &mut self,
        _: &Entity<Workspace>,
        event: &WorkspaceEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            WorkspaceEvent::OpenTab(path) => self.add(Some(path.clone()), window, cx),
            WorkspaceEvent::OpenWindow(path) => {
                let (path, store) = (path.clone(), self.store.clone());
                window.defer(cx, move |_, cx| open_window(Some(path), store, None, cx));
            }
            WorkspaceEvent::Activate(ix) => self.activate(*ix, window, cx),
            WorkspaceEvent::Cycle(step) => {
                let count = self.projects.len() as isize;
                let next = (self.active as isize + step).rem_euclid(count);
                self.activate(next as usize, window, cx);
            }
            WorkspaceEvent::Close(ix) => self.close(*ix, window, cx),
            WorkspaceEvent::Renamed => self.label(cx),
        }
    }
}

impl Render for Frame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.active())
    }
}

#[cfg(test)]
mod tests {
    use super::Frame;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn projects_open_in_tabs_and_keep_their_unsaved_work(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = rsdev_core::platform::canonical(one.path()).unwrap();
        let second = rsdev_core::platform::canonical(two.path()).unwrap();
        std::fs::write(second.join("a.txt"), "un").unwrap();
        let (frame, cx) =
            cx.add_window_view(|window, cx| Frame::new(Some(first.clone()), None, window, cx));
        frame.update_in(cx, |frame, window, cx| {
            frame.add(Some(second.clone()), window, cx);
            assert_eq!((frame.projects.len(), frame.active), (2, 1));
            // Rouvrir un dossier déjà là montre son onglet.
            frame.add(Some(first.clone()), window, cx);
            assert_eq!((frame.projects.len(), frame.active), (2, 0));
        });
        let other = frame.read_with(cx, |frame, _| frame.projects[1].0.clone());
        other.update_in(cx, |workspace, window, cx| {
            workspace.open_file(second.join("a.txt"), window, cx);
            let editor = workspace.active_editor().unwrap();
            editor.update(cx, |editor, cx| {
                gpui_kit::EntityInputHandler::replace_text_in_range(editor, None, "x", window, cx)
            });
        });
        cx.run_until_parked();
        frame.update_in(cx, |frame, window, cx| {
            frame.close(1, window, cx);
            assert_eq!((frame.projects.len(), frame.active), (2, 1), "il prévient");
            frame.close(1, window, cx);
            assert_eq!((frame.projects.len(), frame.active), (1, 0));
            // Le dernier projet ne se ferme pas : la fenêtre resterait vide.
            frame.close(0, window, cx);
            assert_eq!(frame.projects.len(), 1);
        });
    }

    /// Un réglage changé ici arrive dans le dossier commun, et un autre venu de là s'applique à tous les projets ouverts.
    #[gpui_kit::test]
    fn settings_travel_through_the_common_folder(cx: &mut TestAppContext) {
        use rsdev_core::partage::{Link, NAME, Side};
        use rsdev_core::settings::{self, Value};
        cx.update(gpui_kit::init);
        let temp = tempfile::tempdir().unwrap();
        let root = rsdev_core::platform::canonical(temp.path()).unwrap();
        let dirs = ["un", "deux", "ici", "autre", "commun"].map(|name| root.join(name));
        for dir in &dirs {
            std::fs::create_dir(dir).unwrap();
        }
        let [first, second, here, other, common] = dirs;
        let (store, away) = (here.join("state.json"), other.join("state.json"));
        let (frame, cx) = cx
            .add_window_view(|window, cx| Frame::new(Some(first), Some(store.clone()), window, cx));
        frame.update_in(cx, |frame, window, cx| frame.add(Some(second), window, cx));
        cx.run_until_parked();
        cx.update(|_, cx| crate::sharing::join(&store, common.clone(), Side::Here, cx));
        cx.run_until_parked();
        assert_eq!(
            Link::load(&store).map(|link| link.dir),
            Some(common.clone())
        );

        // L'autre machine rejoint le dossier, puis change un réglage.
        let trade = |link: &Link, side| {
            let folder = rsdev_core::partage::read(&common).unwrap();
            let done = rsdev_core::partage::exchange(&away, link, folder.as_deref(), side).unwrap();
            if let Some(text) = &done.write {
                std::fs::write(common.join(NAME), text).unwrap();
            }
            done.link
        };
        let link = trade(&Link::new(common.clone()), Side::Folder);
        let mut state = super::State::load(&away);
        settings::set(&mut state, "tab_size", Value::Text("2".into())).unwrap();
        state.save(&away).unwrap();
        let link = trade(&link, Side::Here);

        // Ici, un autre réglage change : les deux se croisent sans se perdre.
        let active = frame.read_with(cx, |frame, _| frame.active());
        active.update(cx, |w, cx| w.set_light(true, cx));
        cx.run_until_parked();
        frame.read_with(cx, |frame, cx| {
            for (workspace, _) in &frame.projects {
                assert_eq!(workspace.read(cx).indentation(), 2);
            }
        });
        trade(&link, Side::Here);
        assert!(super::State::load(&away).light);

        // Un autre dossier, choisi alors qu'un échange est en cours, le remplace.
        let moved = root.join("deplace");
        std::fs::create_dir(&moved).unwrap();
        cx.update(|_, cx| {
            crate::sharing::sync(&store, cx);
            crate::sharing::join(&store, moved.clone(), Side::Here, cx);
        });
        cx.run_until_parked();
        assert_eq!(Link::load(&store).map(|link| link.dir), Some(moved.clone()));
        assert!(moved.join(NAME).is_file());
        let common = moved;

        // Le dossier disparaît : Kiln le dit, et garde tout.
        std::fs::remove_dir_all(&common).unwrap();
        cx.update(|_, cx| crate::sharing::sync(&store, cx));
        cx.run_until_parked();
        let sharing = cx.update(|_, cx| crate::sharing::shared(cx));
        let problem = sharing.read_with(cx, |s, _| s.problem.clone().unwrap());
        assert!(problem.contains("introuvable"), "{problem}");
        assert_eq!(super::State::load(&store).tab_size, 2);
        cx.update(|_, cx| crate::sharing::stop(&store, cx));
        assert_eq!(Link::load(&store), None);
    }

    /// Une tâche survit à son onglet, prévient, et sa notification rouvre son projet dessus.
    #[gpui_kit::test]
    fn a_task_outlives_its_tab(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        cx.update(|cx| {
            cx.set_app_identity("essai", "Essai");
            crate::background::listen(cx);
        });
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = rsdev_core::platform::canonical(one.path()).unwrap();
        let second = rsdev_core::platform::canonical(two.path()).unwrap();
        // Approuvé dans les réglages, relus à la réouverture : c'est là qu'une tâche pouvait se couper.
        let settings = tempfile::tempdir().unwrap();
        let store = settings.path().join("state.json");
        let mut state = super::State::default();
        rsdev_core::trust::trust(&mut state.trusted_projects, &second);
        state.save(&store).unwrap();
        let (frame, cx) = cx
            .add_window_view(|window, cx| Frame::new(Some(first.clone()), Some(store), window, cx));
        let (atelier, id) = frame.update_in(cx, |frame, window, cx| {
            frame.add(Some(second.clone()), window, cx);
            let atelier = frame.active().read(cx).atelier();
            let id = atelier.update(cx, |atelier, _| atelier.pretend("Corrige"));
            frame.close(1, window, cx);
            assert_eq!(frame.projects.len(), 1);
            (atelier, id)
        });
        cx.run_until_parked();
        assert!(atelier.read_with(cx, |atelier, _| atelier.busy()));
        // Rouvrir le projet la retrouve au travail, et le refermer la laisse encore.
        frame.update_in(cx, |frame, window, cx| {
            frame.add(Some(second.clone()), window, cx);
            assert_eq!(frame.active().read(cx).atelier(), atelier);
            assert!(atelier.read(cx).busy());
            frame.close(1, window, cx);
        });
        cx.run_until_parked();
        assert!(atelier.read_with(cx, |atelier, _| atelier.busy()));
        let status = |cx: &mut gpui_kit::VisualTestContext| {
            frame.read_with(cx, |frame, cx| frame.active().read(cx).status().to_owned())
        };
        assert!(status(cx).contains("continue sa tâche"), "{}", status(cx));

        // Fermer la dernière fenêtre l'arrêterait : Kiln le dit une fois.
        frame.update(cx, |frame, cx| assert!(!frame.confirm_close(cx)));
        assert!(status(cx).contains("« Corrige »"), "{}", status(cx));
        frame.update(cx, |frame, cx| assert!(frame.confirm_close(cx)));

        atelier.update(cx, |atelier, cx| atelier.finish(&id, cx));
        cx.run_until_parked();
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].body.as_ref(), "« Corrige » a échoué");
        assert!(status(cx).ends_with("« Corrige » a échoué"));

        cx.simulate_system_notification_response(gpui_kit::SystemNotificationResponse {
            tag: shown[0].tag.clone(),
            action_id: None,
        });
        cx.run_until_parked();
        frame.read_with(cx, |frame, cx| {
            assert_eq!(frame.projects.len(), 2);
            let active = frame.active();
            let active = active.read(cx);
            assert_eq!(active.root(), Some(second.as_path()));
            assert_eq!(active.atelier(), atelier);
            assert_eq!(atelier.read(cx).selected(), Some(id.as_str()));
        });
    }
}
