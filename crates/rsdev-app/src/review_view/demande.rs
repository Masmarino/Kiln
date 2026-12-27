//! Le formulaire « Créer une pull request » de la relecture : ce qui part, sous quel titre, et ce qu'il faut savoir avant.

use std::collections::BTreeSet;

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputState, Textarea, TextareaState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rsdev_core::atelier::relecture::{
    Change, Kind,
    demande::{Job, Published, Pull, Ready, branch_name, prepare},
};

use super::{ROW, ReviewEvent, ReviewView};
use crate::appearance::icon;

/// Les fichiers nommés avant « et N autres ».
const NAMED: usize = 6;

pub(super) struct Proposal {
    /// Absent tant que GitHub n'a pas répondu.
    ready: Option<Ready>,
    title: Entity<InputState>,
    branch: Entity<InputState>,
    body: Entity<TextareaState>,
    draft: bool,
    /// Les blocs laissés de côté ; un fichier sans bloc compte pour un.
    skipped: BTreeSet<(String, usize)>,
    /// Il ne reste qu'à créer la pull request : rien d'autre ne part sans être coché.
    half: bool,
    clashes: Vec<String>,
    sending: bool,
    error: Option<String>,
}

fn blocks(change: &Change) -> usize {
    change.blocks.len().max(1)
}

/// Les premiers noms d'une liste, et combien d'autres.
fn few(names: &[String]) -> String {
    let shown = names[..names.len().min(NAMED)].join(", ");
    match names.len().saturating_sub(NAMED) {
        0 => shown,
        1 => format!("{shown} et 1 autre"),
        more => format!("{shown} et {more} autres"),
    }
}

impl Proposal {
    /// Ce qui part, dans l'ordre affiché.
    fn parts(&self, changes: &[Change]) -> Vec<(Change, Option<Vec<usize>>)> {
        (changes.iter())
            .filter(|change| change.kind != Kind::Unsupported)
            .filter_map(|change| {
                let kept: Vec<usize> = (0..blocks(change))
                    .filter(|ix| !self.skipped.contains(&(change.path.clone(), *ix)))
                    .collect();
                match kept.len() {
                    0 => None,
                    // En entier : les droits et les fins de ligne partent aussi.
                    n if n == blocks(change) => Some((change.clone(), None)),
                    _ => Some((change.clone(), Some(kept))),
                }
            })
            .collect()
    }
}

impl ReviewView {
    pub(super) fn propose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Celle qui reste à créer garde ce qu'on y avait écrit.
        let half = self.pull.clone().filter(|pull| pull.url.is_none());
        let finishing = half.is_some();
        let draft = half.as_ref().is_some_and(|pull| pull.draft);
        let (title, body) = match &half {
            Some(pull) => (pull.title.clone(), pull.body.clone()),
            None => {
                let title = match (&self.issue, self.fixing) {
                    (Some(issue), _) => issue.title.clone(),
                    (None, Some(number)) => format!("Corrections pour #{number}"),
                    (None, None) => self.title.clone(),
                };
                // La première pull request ferme l'issue ; un commit de plus n'a pas à le redire.
                let closing = (self.issue.as_ref())
                    .filter(|_| self.pull.is_none())
                    .map(|issue| issue.closing())
                    .unwrap_or_default();
                let body = format!("{}\n\n{closing}", self.conclusion);
                (title, body.trim().to_owned())
            }
        };
        let branch = half.map_or_else(
            || match &self.pull {
                // L'ancienne branche est peut-être encore sur GitHub.
                Some(_) => format!("{}-suite", branch_name(&title)),
                None => branch_name(&title),
            },
            |pull| pull.branch,
        );
        let field = |text: String, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).default_value(text))
        };
        self.proposal = Some(Proposal {
            ready: None,
            title: field(title, window, cx),
            branch: field(branch, window, cx),
            body: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(9)
                    .default_value(body)
                    .placeholder("Ce que fait cette pull request")
            }),
            draft,
            half: finishing,
            skipped: BTreeSet::new(),
            clashes: Vec::new(),
            sending: false,
            error: None,
        });
        self.draft = None;
        self.leave_out();
        self.ask(cx);
    }

    /// Quand la branche est déjà partie, ce qui n'en était pas reste de côté.
    pub(super) fn leave_out(&mut self) {
        let Some(proposal) = self.proposal.as_mut().filter(|p| p.half) else {
            return;
        };
        proposal.skipped = (self.changes.iter().flatten())
            .flat_map(|change| (0..blocks(change)).map(|ix| (change.path.clone(), ix)))
            .collect();
    }

    /// Demande à GitHub où irait la pull request.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let (root, before) = (self.root.clone(), self.pull.clone());
        let fixing = self.fixing.is_some();
        let Some(proposal) = &mut self.proposal else {
            return;
        };
        proposal.error = None;
        let asked = proposal.title.entity_id();
        let ready = cx.background_spawn(async move { prepare(&root, before.as_ref(), fixing) });
        cx.spawn(async move |this, cx| {
            let ready = ready.await;
            this.update(cx, |this, cx| {
                // Le formulaire a pu être refermé, puis rouvert.
                let proposal = (this.proposal.as_mut()).filter(|p| p.title.entity_id() == asked);
                if let Some(proposal) = proposal {
                    match ready {
                        Ok(ready) => proposal.ready = Some(ready),
                        Err(error) => proposal.error = Some(error),
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn publish(&mut self, cx: &mut Context<Self>) {
        let changes = self.changes.clone().unwrap_or_default();
        let Some(proposal) = &mut self.proposal else {
            return;
        };
        let Some(ready) = proposal.ready.clone().filter(|_| !proposal.sending) else {
            return;
        };
        let text = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let pull = Pull {
            repository: ready.repository.clone(),
            base: ready.base.clone(),
            branch: match &ready.open {
                Some(open) => open.branch.clone(),
                None => text(&proposal.branch),
            },
            title: text(&proposal.title),
            body: proposal.body.read(cx).value().trim().to_owned(),
            draft: proposal.draft,
            url: ready.open.as_ref().and_then(|open| open.url.clone()),
        };
        let parts = proposal.parts(&changes);
        (proposal.sending, proposal.error) = (true, None);
        proposal.clashes.clear();
        self.working = true;
        cx.emit(ReviewEvent::Publish(Box::new(Job {
            root: self.root.clone(),
            copy: self.copy.clone(),
            parts,
            ready,
            pull,
        })));
        cx.notify();
    }

    pub fn published(
        &mut self,
        done: Result<Published, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.working = false;
        let Some(proposal) = &mut self.proposal else {
            return;
        };
        proposal.sending = false;
        match done {
            Ok(Published::Done(pull)) => {
                self.pull = Some(pull);
                self.proposal = None;
                // Revenir plus loin remettrait à relire ce qui est déjà parti.
                self.undos.clear();
                self.reload(cx);
            }
            Ok(Published::Half(pull, error)) => {
                self.pull = Some(pull);
                self.undos.clear();
                self.propose(window, cx);
                if let Some(proposal) = &mut self.proposal {
                    proposal.error = Some(format!(
                        "La branche est envoyée, mais GitHub n'a pas créé la pull request : {error}"
                    ));
                }
                self.reload(cx);
            }
            Ok(Published::Clash(paths)) => proposal.clashes = paths,
            Err(error) => proposal.error = Some(error),
        }
        cx.notify();
    }

    fn choose(&mut self, path: &str, blocks: std::ops::Range<usize>, keep: bool) {
        let Some(proposal) = &mut self.proposal else {
            return;
        };
        for ix in blocks {
            let key = (path.to_owned(), ix);
            if keep {
                proposal.skipped.remove(&key);
            } else {
                proposal.skipped.insert(key);
            }
        }
    }

    pub(super) fn render_pull_buttons(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.proposal.is_some() {
            return None;
        }
        let left = !self.everything().parts.is_empty();
        let url = self.pull.as_ref().and_then(|pull| pull.url.clone());
        let half = self.pull.is_some() && url.is_none();
        let label = match (&self.pull, half) {
            (_, true) => "Finir la pull request",
            (Some(_), _) => "Ajouter à la pull request",
            (None, _) => "Créer une pull request",
        };
        Some(
            h_flex()
                .gap_2()
                .children(url.map(|url| {
                    Button::new("review-pull-open")
                        .label("Ouvrir la pull request")
                        .small()
                        .ghost()
                        .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url)))
                }))
                .children((left || half).then(|| {
                    Button::new("review-pull")
                        .label(label)
                        .small()
                        .map(|button| {
                            // Le seul endroit où peuvent aller des corrections.
                            if self.fixing.is_some() {
                                button.primary()
                            } else {
                                button.outline()
                            }
                        })
                        .disabled(self.working)
                        .on_click(cx.listener(|this, _, window, cx| this.propose(window, cx)))
                })),
        )
    }

    /// L'en-tête d'un bloc pendant qu'on choisit ce qui part.
    pub(super) fn render_choice(
        &self,
        change: &Change,
        block: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = change.path.clone();
        let kept = self
            .proposal
            .as_ref()
            .is_some_and(|p| !p.skipped.contains(&(path.clone(), block)));
        h_flex()
            .h(px(ROW))
            .min_w_full()
            .px_2()
            .gap_2()
            .text_xs()
            .bg(cx.theme().muted.opacity(0.5))
            .child(
                Checkbox::new(("pull-block", block))
                    .label(format!(
                        "Envoyer le bloc {} sur {}",
                        block + 1,
                        change.blocks.len()
                    ))
                    .checked(kept)
                    .disabled(self.working)
                    .on_click(cx.listener(move |this, keep: &bool, _, cx| {
                        this.choose(&path, block..block + 1, *keep);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    pub(super) fn render_file_choice(
        &self,
        change: &Change,
        cx: &mut Context<Self>,
    ) -> Option<Checkbox> {
        let proposal = self.proposal.as_ref()?;
        if change.kind == Kind::Unsupported {
            return None;
        }
        let (path, count) = (change.path.clone(), blocks(change));
        let kept = (0..count).any(|ix| !proposal.skipped.contains(&(path.clone(), ix)));
        Some(
            Checkbox::new("pull-file")
                .label("Envoyer ce fichier")
                .checked(kept)
                .disabled(self.working)
                .on_click(cx.listener(move |this, keep: &bool, _, cx| {
                    this.choose(&path, 0..count, *keep);
                    cx.notify();
                })),
        )
    }

    pub(super) fn render_proposal(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let proposal = self.proposal.as_ref()?;
        let changes = self.changes.as_deref().unwrap_or_default();
        let parts = proposal.parts(changes);
        let ready = proposal.ready.as_ref();
        let open = ready.and_then(|r| r.open.as_ref());
        let added = open.is_some_and(|pull| pull.url.is_some());
        let note = |text: String, cx: &App| {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(text)
        };
        let warn = |text: String, cx: &App| {
            h_flex()
                .items_start()
                .gap_2()
                .p_2()
                .rounded(px(7.))
                .text_xs()
                .bg(cx.theme().warning.opacity(0.12))
                .child(icon("circle-alert").small().text_color(cx.theme().warning))
                .child(div().flex_1().min_w_0().child(text))
        };
        let label = |text: &'static str| div().text_sm().child(text);
        let mut warnings = Vec::new();
        if let Some(ready) = ready {
            if !ready.missing.is_empty() {
                warnings.push(format!(
                    "Votre dossier diffère de {} sur GitHub : {}. Ces différences ne partent pas. Si la tâche en dépend, la pull request sera incomplète.",
                    ready.base,
                    few(&ready.missing)
                ));
            }
            if !ready.hooks.is_empty() {
                warnings.push(format!(
                    "Kiln ne lance pas les crochets de commit du projet ({}).",
                    ready.hooks.join(", ")
                ));
            }
        }
        if (parts.iter()).any(|(c, _)| c.path.starts_with(".github/")) {
            warnings.push(
                "Elle change des fichiers de .github : les contrôles modifiés s'exécuteront chez GitHub dès l'envoi, avec les droits du dépôt."
                    .into(),
            );
        }
        let what = match (parts.len(), ready) {
            (_, None) if proposal.error.is_none() => "Lecture du dépôt GitHub…".to_owned(),
            (_, None) => String::new(),
            (n, Some(ready)) => {
                let files = match n {
                    0 if proposal.half => "Branche déjà envoyée".to_owned(),
                    0 => "Aucun fichier".to_owned(),
                    1 => "1 fichier".to_owned(),
                    n => format!("{n} fichiers"),
                };
                let seen = if ready.public { "public" } else { "privé" };
                // La branche où arrive le commit : celle de la pull request, ou celle qu'elle vise.
                let branch = open.map_or(&ready.base, |pull| &pull.branch);
                format!(
                    "{files} vers {}, dépôt {seen}, branche {branch}",
                    ready.repository
                )
            }
        };
        let able = ready.is_some()
            && !self.working
            && (!parts.is_empty() || open.is_some_and(|pull| pull.url.is_none()));
        Some(
            v_flex()
                .id("review-proposal")
                .flex_shrink_0()
                .w(px(360.))
                .h_full()
                .p_3()
                .gap_2()
                .overflow_y_scroll()
                .border_l_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if added {
                            "Ajouter à la pull request"
                        } else {
                            "Créer une pull request"
                        }),
                )
                .child(note(what, cx))
                .children(warnings.into_iter().map(|text| warn(text, cx)))
                .child(label(if added { "Message du commit" } else { "Titre" }))
                .child(Input::new(&proposal.title).small())
                .children(open.is_none().then(|| {
                    v_flex()
                        .gap_2()
                        .child(label("Branche à créer"))
                        .child(Input::new(&proposal.branch).small())
                }))
                .child(label(if added { "Détail" } else { "Texte" }))
                .child(Textarea::new(&proposal.body).aria_label("Texte de la pull request"))
                .children((!added).then(|| {
                    Checkbox::new("pull-draft")
                        .label("Brouillon")
                        .checked(proposal.draft)
                        .on_click(cx.listener(|this, draft: &bool, _, cx| {
                            if let Some(proposal) = &mut this.proposal {
                                proposal.draft = *draft;
                            }
                            cx.notify();
                        }))
                }))
                .children((!proposal.clashes.is_empty()).then(|| {
                    warn(
                        format!(
                            "Rien n'est parti : ces fichiers ont changé au même endroit sur GitHub. {}. Laissez-les de côté, ou demandez à l'agent de repartir d'un projet à jour.",
                            few(&proposal.clashes)
                        ),
                        cx,
                    )
                }))
                .children(proposal.error.clone().map(|error| {
                    div()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(error)
                }))
                .child(
                    h_flex()
                        .gap_2()
                        .child(if ready.is_none() && proposal.error.is_some() {
                            Button::new("pull-retry")
                                .label("Réessayer")
                                .small()
                                .outline()
                                .on_click(cx.listener(|this, _, _, cx| this.ask(cx)))
                        } else {
                            Button::new("pull-send")
                                .label(match (proposal.sending, added) {
                                    (true, _) => "Envoi…",
                                    _ if proposal.half && parts.is_empty() => "Créer",
                                    (_, true) => "Envoyer le commit",
                                    _ => "Envoyer et créer",
                                })
                                .small()
                                .primary()
                                .disabled(!able)
                                .on_click(cx.listener(|this, _, _, cx| this.publish(cx)))
                        })
                        .child(
                            Button::new("pull-cancel")
                                .label("Annuler")
                                .small()
                                .ghost()
                                .disabled(proposal.sending)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.proposal = None;
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ReviewEvent, ReviewView};
    use super::few;
    use gpui_kit::TestAppContext;
    use rsdev_core::atelier::{
        Workcopy,
        relecture::demande::{Job, Published, Pull, Ready},
        taches::{Line, Record},
    };
    use rsdev_core::github::issue::Source;
    use std::{cell::RefCell, fs, rc::Rc};

    #[test]
    fn long_lists_are_cut() {
        let names: Vec<String> = (1..=8).map(|n| n.to_string()).collect();
        assert_eq!(few(&names[..2]), "1, 2");
        assert_eq!(few(&names[..7]), "1, 2, 3, 4, 5, 6 et 1 autre");
        assert_eq!(few(&names), "1, 2, 3, 4, 5, 6 et 2 autres");
    }

    #[gpui_kit::test]
    fn the_form_sends_what_is_checked_and_keeps_what_failed(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let dir = tempfile::tempdir().unwrap();
        let root = rsdev_core::platform::canonical(dir.path())
            .unwrap()
            .join("projet");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("a.txt"), "un\ndeux\ntrois\n").unwrap();
        super::super::tests::git(&root, &["init", "-q"]);
        super::super::tests::git(&root, &["add", "."]);
        super::super::tests::git(&root, &["commit", "-qm", "un"]);
        let copy = Workcopy::create(&root, &dir.path().join("tache")).unwrap();
        fs::write(copy.dir.join("a.txt"), "UN\ndeux\nTROIS\n").unwrap();
        fs::write(copy.dir.join("b.txt"), "neuf\n").unwrap();
        fs::write(copy.dir.join("c.txt"), "neuf\n").unwrap();
        let mut record = Record::new(&root, "Corriger a");
        record.say(Line::Said("C'est corrigé.".into()));
        record.issue = Some(Source {
            repository: "x/y".into(),
            number: 12,
            title: "Total faux".into(),
        });
        let (view, cx) = cx.add_window_view(|_, cx| ReviewView::new(copy, &record, cx));
        cx.run_until_parked();
        let jobs = Rc::new(RefCell::new(Vec::<Job>::new()));
        let seen = jobs.clone();
        let _events = cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event, _| {
                if let ReviewEvent::Publish(job) = event {
                    seen.borrow_mut().push((**job).clone());
                }
            })
        });
        view.update_in(cx, |view, window, cx| view.propose(window, cx));
        cx.run_until_parked();
        view.update(cx, |view, cx| {
            // Sans dépôt distant, rien ne peut partir.
            let proposal = view.proposal.as_mut().unwrap();
            assert!(proposal.error.is_some() && proposal.ready.is_none());
            view.publish(cx);
            let proposal = view.proposal.as_mut().unwrap();
            assert!(!proposal.sending);
            proposal.ready = Some(Ready {
                base: "main".into(),
                ..Ready::default()
            });
            view.choose("a.txt", 0..1, false);
            view.choose("b.txt", 0..1, false);
            view.publish(cx);
            view.publish(cx);
        });
        let job = jobs.borrow_mut().pop().unwrap();
        assert!(jobs.borrow().is_empty(), "un clic, un envoi");
        let sent: Vec<_> = (job.parts.iter())
            .map(|(c, blocks)| (c.path.as_str(), blocks.clone()))
            .collect();
        assert_eq!(sent, [("a.txt", Some(vec![1])), ("c.txt", None)]);
        assert_eq!(
            (
                job.pull.title.as_str(),
                job.pull.branch.as_str(),
                job.pull.body.as_str()
            ),
            (
                "Total faux",
                "kiln/total-faux",
                "C'est corrigé.\n\nCloses x/y#12"
            )
        );
        // Un désaccord garde le formulaire et les choix.
        view.update_in(cx, |view, window, cx| {
            view.published(Ok(Published::Clash(vec!["a.txt".into()])), window, cx);
            let proposal = view.proposal.as_ref().unwrap();
            assert!(proposal.clashes == ["a.txt"] && proposal.skipped.len() == 2);
            // La branche est partie sans pull request : on peut finir, avec le même titre.
            let pull = Pull {
                title: "Mon titre".into(),
                ..job.pull.clone()
            };
            view.published(Ok(Published::Half(pull, "panne".into())), window, cx);
            let proposal = view.proposal.as_ref().unwrap();
            assert_eq!(proposal.title.read(cx).value(), "Mon titre");
            assert!(proposal.error.as_ref().unwrap().contains("panne"));
        });
        cx.run_until_parked();
        view.update_in(cx, |view, window, cx| {
            let proposal = view.proposal.as_ref().unwrap();
            let left = proposal.parts(view.changes.as_deref().unwrap());
            assert!(left.is_empty(), "rien ne part sans être recoché");
            let pull = Pull {
                url: Some("https://x".into()),
                ..job.pull.clone()
            };
            view.published(Ok(Published::Done(pull)), window, cx);
            assert!(view.proposal.is_none() && view.pull.is_some());
        });
        cx.run_until_parked();
    }
}
