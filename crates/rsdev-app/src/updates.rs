//! Les mises à jour, communes à toutes les fenêtres : cherchées au lancement puis régulièrement, téléchargées et
//! vérifiées en arrière-plan, installées d'un clic sur le bouton de la barre de titre.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rsdev_core::update::{self, Package, Release};

use crate::frame::workspaces;

/// Le temps entre deux recherches, comme SkollN.
const INTERVAL: Duration = Duration::from_secs(if cfg!(windows) { 3600 } else { 6 * 3600 });
/// Le temps que « Commande copiée » reste affiché.
const BRIEF: Duration = Duration::from_secs(8);
/// Le numéro de la version en cours d'installation : encore là au lancement suivant, elle n'a peut-être pas abouti.
const PENDING: &str = "en-cours";

struct Shared(Entity<Updates>);
impl Global for Shared {}

#[derive(Default)]
pub struct Updates {
    dir: PathBuf,
    /// La recherche régulière est coupée (réglage).
    off: bool,
    /// Une publication plus récente que ce Kiln.
    release: Option<Release>,
    /// Son fichier, téléchargé et vérifié.
    package: Option<Package>,
    downloading: bool,
    /// « Mettre à jour » a été choisi : le fichier s'installe dès qu'il est là.
    wanted: bool,
    percent: Arc<AtomicU8>,
    installing: bool,
    problem: Option<String>,
    /// Sous Linux, la commande d'installation vient d'être copiée.
    copied: bool,
}

/// Ce que montre le bouton.
#[derive(Debug, PartialEq)]
struct Badge {
    label: String,
    active: bool,
    failed: bool,
}

/// L'état commun, créé à la première demande ; rien n'est cherché avant [`start`].
pub fn shared(cx: &mut App) -> Entity<Updates> {
    if let Some(shared) = cx.try_global::<Shared>() {
        return shared.0.clone();
    }
    let updates = cx.new(|_| Updates::default());
    cx.set_global(Shared(updates.clone()));
    updates
}

/// Commence la recherche régulière. `store` : le fichier des réglages, à côté duquel les mises à jour se téléchargent.
pub fn start(store: Option<&Path>, off: bool, cx: &mut App) {
    if update::current_app().is_none() {
        return;
    }
    shared(cx).update(cx, |this, cx| {
        this.set_dir(store);
        this.off = off;
        if let Some(version) = missed(&this.dir, update::CURRENT) {
            this.problem = Some(format!(
                "Kiln {version} ne s'est pas installé : l'ancienne version est restée. Vous pouvez réessayer"
            ));
        }
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(off) = this.update(cx, |this, _| this.off) else {
                    return;
                };
                if !off {
                    let found = cx.background_spawn(async { update::latest() }).await;
                    // Sans réseau, rien n'est dit : la prochaine recherche réessaiera.
                    if let Ok(Some(release)) = found {
                        this.update(cx, |this, cx| this.found(release, cx)).ok();
                    }
                }
                cx.background_executor().timer(INTERVAL).await;
            }
        })
        .detach();
    });
}

/// La version dont l'installation n'a pas abouti ; la marque est effacée.
fn missed(dir: &Path, current: &str) -> Option<String> {
    let mark = dir.join(PENDING);
    let version = std::fs::read_to_string(&mark).ok()?;
    let _ = std::fs::remove_file(mark);
    let version = version.trim().to_owned();
    update::is_newer(&version, current).then_some(version)
}

/// Un clic sur le bouton : installer ce qui est prêt, sinon le télécharger d'abord.
pub fn press(cx: &mut App) {
    let updates = shared(cx);
    let ready = updates.update(cx, |this, cx| {
        if this.installing || this.wanted {
            return false;
        }
        this.problem = None;
        cx.notify();
        if this.package.is_some() {
            return true;
        }
        match &this.release {
            // Rien à installer d'ici : un Kiln compilé, ou une publication sans fichier pour ce système.
            Some(release) if release.archive.is_none() || update::current_app().is_none() => {
                cx.open_url(&release.url);
            }
            Some(_) => {
                this.wanted = true;
                this.download(cx);
            }
            None => this.search_again(cx),
        }
        false
    });
    if ready {
        install(cx);
    }
}

/// Confie le remplacement à l'aide, qui relancera Kiln, puis ferme. Aucun fichier non enregistré n'est perdu sans
/// un second clic.
fn install(cx: &mut App) {
    let updates = shared(cx);
    let Some(package) = updates.read(cx).package.clone() else {
        return;
    };
    let app = update::current_app();
    let refused = match &app {
        Some(app) => update::installable(&package, app).err(),
        None => Some("Kiln ne tourne pas depuis une installation qu'il peut remplacer".into()),
    };
    if let Some(why) = refused {
        return updates.update(cx, |this, cx| {
            this.wanted = false;
            match update::command(&package) {
                Some(command) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(command));
                    this.copied = true;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(BRIEF).await;
                        this.update(cx, |this, cx| {
                            this.copied = false;
                            cx.notify();
                        })
                        .ok();
                    })
                    .detach();
                }
                None => {
                    cx.reveal_path(&package.file);
                    this.problem = Some(why);
                }
            }
            cx.notify();
        });
    }
    let open = workspaces(cx);
    let mut ready = true;
    for workspace in &open {
        ready &= workspace.update(cx, |w, cx| w.confirm_update(cx));
    }
    if let Some(warning) = crate::background::warning("mettez à jour de nouveau", cx) {
        for workspace in &open {
            workspace.update(cx, |w, cx| w.warn(warning.clone(), ready, cx));
        }
        ready = false;
    }
    updates.update(cx, |this, cx| {
        this.wanted = false;
        this.installing = ready;
        cx.notify();
    });
    let Some(app) = app.filter(|_| ready) else {
        return;
    };
    for workspace in &open {
        workspace.update(cx, |w, cx| w.save_session(cx));
    }
    let mark = updates.read(cx).dir.join(PENDING);
    let version = package.version.clone();
    let done = cx.background_spawn(async move {
        std::fs::write(&mark, version).map_err(|e| e.to_string())?;
        update::install(&package, &app).inspect_err(|_| {
            let _ = std::fs::remove_file(&mark);
        })
    });
    cx.spawn(async move |cx| match done.await {
        Ok(()) => cx.update(|cx| cx.quit()),
        Err(error) => updates.update(cx, |this, cx| {
            this.installing = false;
            this.package = None;
            this.problem = Some(error);
            cx.notify();
        }),
    })
    .detach();
}

impl Updates {
    pub fn set_dir(&mut self, store: Option<&Path>) {
        self.dir = store
            .and_then(Path::parent)
            .map_or_else(|| std::env::temp_dir().join("kiln"), Path::to_path_buf)
            .join("updates");
    }

    pub fn set_off(&mut self, off: bool) {
        self.off = off;
    }

    /// Le numéro de la version plus récente, si l'on en connaît une.
    pub fn newer(&self) -> Option<&str> {
        self.release.as_ref().map(|r| r.tag.trim_start_matches('v'))
    }

    /// La réponse d'une recherche. Une version plus récente se télécharge en arrière-plan.
    pub fn found(&mut self, release: Release, cx: &mut Context<Self>) {
        let known = self.release.as_ref().map_or(update::CURRENT, |r| &r.tag);
        if self.installing || self.wanted || !update::is_newer(&release.tag, known) {
            return;
        }
        let downloadable = release.archive.is_some() && update::current_app().is_some();
        self.release = Some(release);
        self.package = None;
        if downloadable {
            self.download(cx);
        }
        cx.notify();
    }

    /// Après une installation ratée, avant que la publication soit de nouveau connue.
    fn search_again(&mut self, cx: &mut Context<Self>) {
        self.wanted = true;
        cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async { update::latest() }).await;
            this.update(cx, |this, cx| {
                if this.release.is_some() {
                    return this.download(cx);
                }
                match found {
                    Ok(Some(release)) if release.newer_than_current() => {
                        this.release = Some(release);
                        this.download(cx);
                    }
                    Ok(_) => this.wanted = false,
                    Err(error) => this.fail(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn fail(&mut self, error: String) {
        self.wanted = false;
        self.problem = Some(error);
    }

    fn download(&mut self, cx: &mut Context<Self>) {
        let Some(release) = self.release.clone().filter(|_| !self.downloading) else {
            return;
        };
        self.downloading = true;
        self.percent = Arc::default();
        let (dir, percent, tag) = (self.dir.clone(), self.percent.clone(), release.tag.clone());
        let done = cx.background_spawn(async move {
            let package =
                update::download(&release, &dir, &|p| percent.store(p, Ordering::Relaxed))?;
            update::tidy(&dir, &package.file);
            Ok(package)
        });
        cx.spawn(async move |this, cx| {
            let result = done.await;
            let install_now = this.update(cx, |this, cx| {
                this.downloading = false;
                cx.notify();
                // Une publication plus récente est arrivée pendant ce temps : c'est elle qu'il faut.
                if this.release.as_ref().is_some_and(|r| r.tag != tag) {
                    this.download(cx);
                    return false;
                }
                match result {
                    Ok(package) => this.package = Some(package),
                    // En arrière-plan, l'échec ne se dit pas : un clic réessaiera.
                    Err(error) if this.wanted => this.fail(error),
                    Err(_) => {}
                }
                this.wanted
            });
            if let Ok(true) = install_now {
                cx.update(install);
            }
        })
        .detach();
        // La progression, tant que le téléchargement dure.
        cx.spawn(async move |this, cx| {
            let mut shown = 0;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let going = this.update(cx, |this, cx| {
                    let percent = this.percent.load(Ordering::Relaxed);
                    if this.wanted && percent != shown {
                        shown = percent;
                        cx.notify();
                    }
                    this.downloading
                });
                if !matches!(going, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    fn badge(&self) -> Option<Badge> {
        let (label, active, failed) = if self.installing {
            ("Installation…".to_owned(), false, false)
        } else if self.problem.is_some() {
            ("Réessayer la mise à jour".to_owned(), true, true)
        } else if self.wanted {
            let label = match self.percent.load(Ordering::Relaxed) {
                0 => "Mise à jour…".to_owned(),
                percent => format!("Mise à jour… {percent} %"),
            };
            (label, false, false)
        } else if self.copied {
            ("Commande copiée".to_owned(), true, false)
        } else {
            self.release.as_ref()?;
            ("Mettre à jour".to_owned(), true, false)
        };
        Some(Badge {
            label,
            active,
            failed,
        })
    }

    /// Ce qu'un clic fera, ou ce qui a échoué.
    fn help(&self) -> String {
        if let Some(problem) = &self.problem {
            return problem.clone();
        }
        let version = self.newer().unwrap_or_default();
        if self.installing || self.wanted {
            return "Le fichier est vérifié (sa signature et son empreinte) avant d'être installé"
                .into();
        }
        if let Some(command) = self.package.as_ref().and_then(update::command) {
            return format!("Copier la commande qui installe Kiln {version} : {command}");
        }
        if self.package.is_some() {
            format!("Installer Kiln {version} et redémarrer")
        } else if update::current_app().is_none() {
            format!("Ouvrir la page de Kiln {version}")
        } else {
            format!("Télécharger et installer Kiln {version}, puis redémarrer")
        }
    }

    /// Le bouton de la barre de titre, comme celui de SkollN mais avec l'arrondi de ses voisins : vert, orange pour
    /// réessayer. `compact` : sans son texte, quand la fenêtre est étroite.
    pub fn render_button(&self, compact: bool, cx: &App) -> Option<AnyElement> {
        let badge = self.badge()?;
        // Les couleurs de SkollN : celles des thèmes de Kiln sont trop claires pour un texte blanc.
        let dark = cx.theme().is_dark();
        let (color, glyph) = match (badge.failed, dark) {
            (false, true) => (0x3FBF95, "arrow-down"),
            (false, false) => (0x15805D, "arrow-down"),
            (true, true) => (0xF5B13D, "refresh-cw"),
            (true, false) => (0x9A5B04, "refresh-cw"),
        };
        let color = Hsla::from(rgb(color));
        let help: SharedString = self.help().into();
        let element = h_flex()
            .id("update-button")
            .role(Role::Button)
            .aria_label(SharedString::from(badge.label.clone()))
            .flex_shrink_0()
            .gap(px(4.))
            .h(px(22.))
            .px(px(if compact { 5. } else { 7. }))
            .rounded(px(6.))
            .bg(color)
            .child(
                h_flex()
                    .size(px(12.))
                    .justify_center()
                    .rounded_full()
                    .bg(white())
                    .text_color(color)
                    .child(crate::appearance::icon(glyph).size(px(9.))),
            )
            .when(!compact, |d| {
                d.child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(white())
                        .child(badge.label),
                )
            })
            .tooltip(move |window, cx| Tooltip::new(help.clone()).build(window, cx));
        Some(if badge.active {
            element
                .cursor_pointer()
                .hover(move |d| d.bg(color.opacity(0.85)))
                .active(move |d| d.bg(color.opacity(0.7)))
                // Après l'événement : l'installation passe par tous les projets ouverts, dont celui-ci.
                .on_click(|_, _, cx| cx.defer(press))
                .into_any_element()
        } else {
            element.opacity(0.85).into_any_element()
        })
    }

    /// Les états de le bouton, pour les captures.
    #[cfg(feature = "capture")]
    pub fn example(&mut self, scene: &str, cx: &mut Context<Self>) {
        self.release = Some(release("v9.9.9"));
        self.wanted = scene == "progression";
        self.percent.store(42, Ordering::Relaxed);
        self.problem = (scene == "echec").then(|| "GitHub injoignable".to_owned());
        cx.notify();
    }
}

#[cfg(any(test, feature = "capture"))]
fn release(tag: &str) -> Release {
    Release {
        tag: tag.into(),
        name: String::new(),
        notes: String::new(),
        url: String::new(),
        archive: None,
        sha256: None,
        manifest: None,
        urls: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use gpui_kit::TestAppContext;
    use rsdev_core::update;

    use super::{PENDING, Updates, missed, release, shared};

    fn label(updates: &Updates) -> Option<String> {
        updates.badge().map(|p| p.label)
    }

    #[test]
    fn the_button_follows_the_update() {
        let mut u = Updates::default();
        assert_eq!(u.badge(), None);
        u.release = Some(release("v9.0.0"));
        assert_eq!(label(&u).as_deref(), Some("Mettre à jour"));
        u.wanted = true;
        assert_eq!(label(&u).as_deref(), Some("Mise à jour…"));
        u.percent.store(42, Ordering::Relaxed);
        assert_eq!(label(&u).as_deref(), Some("Mise à jour… 42 %"));
        assert!(!u.badge().unwrap().active);
        u.fail("coupé".into());
        let badge = u.badge().unwrap();
        assert!(badge.active && badge.failed);
        assert_eq!(u.help(), "coupé");
        u.problem = None;
        u.installing = true;
        assert_eq!(label(&u).as_deref(), Some("Installation…"));
    }

    #[gpui_kit::test]
    fn only_a_newer_release_shows_the_button(cx: &mut TestAppContext) {
        let updates = cx.update(shared);
        updates.update(cx, |u, cx| {
            u.found(release(update::CURRENT), cx);
            assert_eq!(u.badge(), None);
            u.found(release("v98.0.0"), cx);
            u.found(release("v97.0.0"), cx);
            assert_eq!(u.newer(), Some("98.0.0"));
            u.found(release("v99.0.0"), cx);
            assert_eq!(u.newer(), Some("99.0.0"));
        });
    }

    #[test]
    fn a_failed_installation_is_told_once() {
        let dir = tempfile::tempdir().unwrap();
        let mark = dir.path().join(PENDING);
        std::fs::write(&mark, "9.0.0").unwrap();
        assert_eq!(missed(dir.path(), "1.0.0").as_deref(), Some("9.0.0"));
        assert_eq!(missed(dir.path(), "1.0.0"), None);
        std::fs::write(&mark, "9.0.0").unwrap();
        assert_eq!(missed(dir.path(), "9.0.0"), None);
        assert!(!mark.exists());
    }
}
