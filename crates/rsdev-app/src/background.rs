//! Les tâches de l'atelier, vues de toute l'application : celles que plus aucun onglet ne montre
//! continuent ici, l'utilisateur est prévenu hors de Kiln, et rien ne se coupe sans le dire.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use gpui_kit::*;

use crate::{atelier_view::Atelier, frame};

/// Le temps laissé pour redemander à quitter.
const AGAIN: Duration = Duration::from_secs(30);

/// Le début des étiquettes de nos notifications.
const TAG: &str = "atelier:";

#[derive(Default)]
struct Tasks {
    all: Vec<WeakEntity<Atelier>>,
    /// Les ateliers qui travaillent pour un projet qu'on ne montre plus.
    kept: Vec<Entity<Atelier>>,
    /// Les tâches qu'on a dit devoir arrêter, et quand.
    warned: Option<(Vec<String>, Instant)>,
}

impl Global for Tasks {}

pub fn register(atelier: WeakEntity<Atelier>, cx: &mut App) {
    let all = &mut cx.default_global::<Tasks>().all;
    all.retain(|a| a.upgrade().is_some());
    all.push(atelier);
}

/// Laisse finir ce que fait `atelier`, dont l'onglet s'en va. Faux s'il ne faisait rien.
pub fn keep(atelier: &Entity<Atelier>, cx: &mut App) -> bool {
    if !atelier.read(cx).busy() {
        return false;
    }
    let mut kept = std::mem::take(&mut cx.default_global::<Tasks>().kept);
    // Ceux qui ont fini n'ont plus rien à dire : tout est sur le disque.
    kept.retain(|a| a != atelier && a.read(cx).busy());
    kept.push(atelier.clone());
    cx.global_mut::<Tasks>().kept = kept;
    cx.defer(|cx| {
        frame::announce(
            "L'atelier continue sa tâche : rouvrez le projet pour la suivre",
            cx,
        )
    });
    true
}

/// L'atelier gardé pour ce projet, à montrer de nouveau.
pub fn resume(root: &Path, cx: &mut App) -> Option<Entity<Atelier>> {
    let kept = &cx.try_global::<Tasks>()?.kept;
    let ix = kept.iter().position(|a| a.read(cx).root() == Some(root))?;
    Some(cx.global_mut::<Tasks>().kept.remove(ix))
}

/// Ce que quitter arrêterait, à dire une fois : rien si l'utilisateur vient d'être prévenu.
/// `again` est le geste à refaire.
pub fn warning(again: &str, cx: &mut App) -> Option<String> {
    let all = &cx.try_global::<Tasks>()?.all;
    let ateliers = all.iter().filter_map(WeakEntity::upgrade);
    let (ids, titles): (Vec<String>, Vec<String>) =
        ateliers.flat_map(|a| a.read(cx).working()).unzip();
    let tasks = cx.global_mut::<Tasks>();
    let known = (tasks.warned.take())
        .is_some_and(|(told, at)| at.elapsed() < AGAIN && ids.iter().all(|id| told.contains(id)));
    if ids.is_empty() || known {
        return None;
    }
    tasks.warned = Some((ids, Instant::now()));
    Some(match &titles[..] {
        [title] => format!("L'atelier travaille encore sur « {title} » : {again} pour l'arrêter"),
        more => format!(
            "{} tâches de l'atelier ne sont pas finies : {again} pour les arrêter",
            more.len()
        ),
    })
}

/// Dit où en est une tâche : dans Kiln, et par le système si on ne regarde pas son projet.
pub fn tell(root: &Path, id: &str, said: String, cx: &mut App) {
    let (root, tag) = (root.to_owned(), tag(root, id));
    // Après l'événement : le projet qui l'a reçu est encore pris.
    cx.defer(move |cx| {
        if !frame::report(&root, &said, cx) {
            cx.show_system_notification(SystemNotification {
                tag: tag.into(),
                title: format!("Atelier, {}", frame::name(&root)).into(),
                body: said.into(),
                actions: Vec::new(),
            });
        }
    });
}

/// Retire la notification d'une tâche à qui on vient de répondre.
pub fn hush(root: &Path, id: &str, cx: &App) {
    cx.dismiss_system_notification(&tag(root, id)).detach();
}

fn tag(root: &Path, id: &str) -> String {
    format!("{TAG}{id}:{}", root.display())
}

fn untag(tag: &str) -> Option<(PathBuf, &str)> {
    let (id, root) = tag.strip_prefix(TAG)?.split_once(':')?;
    Some((root.into(), id))
}

/// Cliquer sur une notification montre la tâche. Elle n'accorde jamais rien.
pub fn listen(cx: &App) {
    cx.on_system_notification_response(|response, cx| {
        if let Some((root, id)) = untag(&response.tag) {
            frame::show_task(root, id.to_owned(), cx);
        } else {
            cx.activate(true);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{tag, untag};
    use std::path::Path;

    #[test]
    fn a_notification_leads_back_to_its_task() {
        for root in ["/a/b c", r"C:\a\b:c"] {
            assert_eq!(
                untag(&tag(Path::new(root), "0f")),
                Some((root.into(), "0f"))
            );
        }
        assert_eq!(untag("service:x"), None);
    }
}
