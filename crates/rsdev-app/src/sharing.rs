//! Le partage des réglages entre machines, commun à toutes les fenêtres : un échange au lancement, au retour dans Kiln et après
//! chaque réglage changé. Le dossier commun peut être lent : il ne se lit et ne s'écrit qu'en arrière-plan.

use std::path::{Path, PathBuf};

use gpui_kit::*;
use rsdev_core::partage::{self, Exchange, Link, Side};

struct Shared(Entity<Sharing>);
impl Global for Shared {}

#[derive(Default)]
pub struct Sharing {
    /// Le dossier commun, quand le partage est actif.
    pub dir: Option<PathBuf>,
    pub busy: bool,
    /// Un réglage a changé pendant un échange : il en faut un autre.
    again: bool,
    /// Un dossier choisi pendant un échange attend son tour.
    next: Option<(PathBuf, Side)>,
    /// Pourquoi le dernier échange n'a pas abouti.
    pub problem: Option<String>,
}

pub fn shared(cx: &mut App) -> Entity<Sharing> {
    if let Some(shared) = cx.try_global::<Shared>() {
        return shared.0.clone();
    }
    let sharing = cx.new(|_| Sharing::default());
    cx.set_global(Shared(sharing.clone()));
    sharing
}

/// Échange avec le dossier commun, si cette machine en a un.
pub fn sync(store: &Path, cx: &mut App) {
    if let Some(link) = Link::load(store) {
        run(store.to_owned(), link, None, cx);
    }
}

/// Commence à partager dans `dir` ; `side` dit quels réglages gagnent cette première fois.
pub fn join(store: &Path, dir: PathBuf, side: Side, cx: &mut App) {
    run(store.to_owned(), Link::new(dir), Some(side), cx);
}

pub fn stop(store: &Path, cx: &mut App) {
    let error = Link::forget(store).err();
    shared(cx).update(cx, |this, cx| {
        if error.is_none() {
            this.dir = None;
        }
        this.problem = error;
        cx.notify();
    });
}

/// `joining` : un dossier qu'on vient de choisir, et qui gagne cette première fois.
fn run(store: PathBuf, link: Link, joining: Option<Side>, cx: &mut App) {
    let sharing = shared(cx);
    let started = sharing.update(cx, |this, cx| {
        if this.busy {
            match joining {
                Some(side) => this.next = Some((link.dir.clone(), side)),
                None => this.again = true,
            }
        }
        cx.notify();
        !std::mem::replace(&mut this.busy, true)
    });
    if !started {
        return;
    }
    cx.spawn(async move |cx| {
        let done = trade(&store, &link, joining, cx).await;
        cx.update(|cx| {
            let (again, next, news) = sharing.update(cx, |this, cx| {
                this.busy = false;
                let problem = done.err();
                // Le même ennui n'est dit qu'une fois : un disque débranché ne se rappelle pas à chaque retour.
                let news = problem.clone().filter(|_| problem != this.problem);
                this.problem = problem;
                this.dir = Link::load(&store).map(|link| link.dir);
                cx.notify();
                (std::mem::take(&mut this.again), this.next.take(), news)
            });
            if let Some(news) = news {
                crate::frame::announce(&format!("Réglages non partagés : {news}"), cx);
            }
            if let Some((dir, side)) = next {
                join(&store, dir, side, cx);
            } else if again {
                sync(&store, cx);
            }
        });
    })
    .detach();
}

async fn trade(
    store: &Path,
    link: &Link,
    joining: Option<Side>,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    // Une autre machine peut écrire entre la lecture et l'écriture : on recommence alors avec ce qu'elle a mis.
    for _ in 0..3 {
        let dir = link.dir.clone();
        let folder = cx
            .background_executor()
            .spawn(async move { partage::read(&dir) })
            .await?;
        let Some(Exchange {
            link: next,
            write,
            arrived,
        }) = cx.update(|cx| {
            // Le partage a pu être arrêté, ou le dossier changé, pendant la lecture.
            let kept = Link::load(store).map(|link| link.dir);
            if joining.is_none() && kept.as_ref() != Some(&link.dir) {
                return Ok(None);
            }
            let side = joining.unwrap_or(Side::Here);
            let done = partage::exchange(store, link, folder.as_deref(), side)?;
            if !done.arrived.is_empty() {
                crate::frame::settings_arrived(done.shortcuts(), cx);
            }
            Ok::<_, String>(Some(done))
        })?
        else {
            return Ok(());
        };
        let count = arrived.len();
        if let Some(text) = write {
            let dir = link.dir.clone();
            let written = cx
                .background_executor()
                .spawn(async move { partage::write(&dir, folder.as_deref(), &text) })
                .await?;
            if !written {
                continue;
            }
        }
        return cx.update(|cx| {
            let kept = Link::load(store).map(|link| link.dir);
            if joining.is_none() && kept.as_ref() != Some(&link.dir) {
                return Ok(());
            }
            next.save(store)?;
            if count > 0 {
                crate::frame::announce(
                    &format!("{count} réglage(s) reçu(s) du dossier commun"),
                    cx,
                );
            }
            Ok(())
        });
    }
    Err("le fichier commun change sans arrêt ; nouvel essai plus tard".into())
}
