//! Relire une pull request sans changer de branche : ses fichiers à gauche, ses lignes au milieu, ce qui s'y dit à droite.
//! L'avis se prépare ici et part en une fois.

use std::{collections::BTreeSet, path::PathBuf};

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Textarea, TextareaState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rsdev_core::{
    atelier::relecture::{Change, Kind},
    github::{
        self,
        avis::{Comment, Draft, Reading, Reply, Said, Side, Thread, Verdict},
        corriger::{self, Item},
        issue::Brief,
    },
};

use crate::{
    appearance::{MONO, icon},
    review_view::lignes::{self, ROW, Row},
    widgets::{empty_state, section_tab},
};

pub enum PullEvent {
    /// L'avis est parti.
    Sent(u32),
    Failed(String),
    /// À faire corriger par l'agent.
    Hand(Box<Brief>),
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    File,
    Talk,
    Mine,
    Fix,
}

/// Ce qu'on est en train d'écrire.
#[derive(Clone, PartialEq, Eq)]
enum Target {
    Line(Comment),
    Thread(String),
}

pub struct PullView {
    root: PathBuf,
    /// Où se gardent les avis en préparation.
    store: Result<PathBuf, String>,
    url: String,
    number: u32,
    reading: Option<Reading>,
    error: Option<String>,
    selected: usize,
    rows: Vec<Row>,
    widest: usize,
    scroll: UniformListScrollHandle,
    tab: Tab,
    draft: Draft,
    /// L'avis tel qu'il est sur le disque.
    kept: Draft,
    writing: Option<(Target, Entity<TextareaState>)>,
    body: Entity<TextareaState>,
    verdict: Verdict,
    /// Pourquoi l'avis n'est pas parti, ou ce qu'il faut savoir avant.
    notice: Option<String>,
    loading: bool,
    sending: bool,
    /// Ce que l'agent aura à corriger.
    chosen: BTreeSet<Item>,
    /// La demande se prépare : les journaux se téléchargent.
    preparing: bool,
    _watch: Vec<Subscription>,
}

impl EventEmitter<PullEvent> for PullView {}

impl PullView {
    pub fn new(
        root: PathBuf,
        url: String,
        number: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let body = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(6)
                .placeholder("Votre avis sur l'ensemble")
        });
        let watch = vec![
            // Fermer Kiln ne doit pas perdre un avis commencé.
            cx.observe(&body, |this, _, cx| this.keep(cx)),
            cx.on_release(|this, cx| {
                this.add(cx);
                this.keep(cx);
            }),
        ];
        Self {
            root,
            store: Draft::store(),
            url,
            number,
            reading: None,
            error: None,
            selected: 0,
            rows: Vec::new(),
            widest: 0,
            scroll: UniformListScrollHandle::new(),
            tab: Tab::Talk,
            draft: Draft::default(),
            kept: Draft::default(),
            writing: None,
            body,
            verdict: Verdict::Comment,
            notice: None,
            loading: false,
            sending: false,
            chosen: BTreeSet::new(),
            preparing: false,
            _watch: watch,
        }
    }

    /// Lit la pull request, ou la relit : l'avis commencé reste.
    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.sending {
            return;
        }
        self.add(cx);
        self.loading = true;
        self.error = None;
        let (root, url, store) = (self.root.clone(), self.url.clone(), self.store.clone());
        let read = cx.background_spawn(async move {
            let reading = github::avis::read(&root, &url)?;
            let draft = store.map_or_else(
                |_| Draft::default(),
                |store| Draft::load(&store, &reading.address),
            );
            Ok((reading, draft))
        });
        cx.spawn_in(window, async move |this, cx| {
            let read: Result<_, String> = read.await;
            this.update_in(cx, |this, window, cx| {
                this.loading = false;
                match read {
                    Ok((reading, draft)) => this.show(reading, draft, window, cx),
                    // Ce qui est déjà lu reste à l'écran.
                    Err(error) if this.reading.is_some() => {
                        this.notice = Some(format!("Pas actualisée : {error}."))
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn show(
        &mut self,
        reading: Reading,
        stored: Draft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = self.change().map(|c| c.path.clone());
        // À la première lecture, l'avis vient du disque ; ensuite, celui de l'écran fait foi.
        let mut draft = if self.reading.is_some() {
            self.written(cx)
        } else {
            self.kept = stored.clone();
            stored
        };
        self.notice = draft.settle(&reading).then(|| {
            "La pull request a changé : ce qui portait sur des lignes ou des discussions disparues est maintenant dans le texte de votre avis."
                .into()
        });
        if self.notice.is_some() {
            self.tab = Tab::Mine;
        }
        // Une réponse en cours d'écriture perd son champ si sa discussion n'est plus là ; `load` l'a déjà rangée.
        self.writing = None;
        let text = draft.body.clone();
        self.draft = draft;
        if reading.mine {
            self.verdict = Verdict::Comment;
        }
        let ix = path
            .and_then(|path| reading.changes.iter().position(|c| c.path == path))
            .unwrap_or(0);
        // Ce qui est nouveau est à regarder : on repart des choix proposés.
        self.chosen = (corriger::items(&reading).into_iter())
            .filter_map(|(item, checked)| checked.then_some(item))
            .collect();
        self.reading = Some(reading);
        self.body
            .update(cx, |field, cx| field.set_value(text, window, cx));
        self.select(ix);
        self.keep(cx);
    }

    fn change(&self) -> Option<&Change> {
        self.reading.as_ref()?.changes.get(self.selected)
    }

    fn select(&mut self, ix: usize) {
        if ix != self.selected {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        self.selected = ix;
        (self.rows, self.widest) = self.change().map(lignes::rows).unwrap_or_default();
    }

    /// L'avis tel qu'il est à l'écran.
    fn written(&self, cx: &App) -> Draft {
        Draft {
            body: self.body.read(cx).value().to_string(),
            ..self.draft.clone()
        }
    }

    /// Garde l'avis sur le disque s'il a changé.
    fn keep(&mut self, cx: &mut App) {
        let Some(reading) = &self.reading else {
            return;
        };
        let draft = self.written(cx);
        if draft != self.kept {
            let saved = (self.store.clone()).and_then(|store| draft.save(&store, &reading.address));
            if let Err(error) = saved {
                self.notice = Some(format!(
                    "Votre avis n'est pas gardé sur le disque : {error}"
                ));
            }
            self.kept = draft;
        }
    }

    fn write(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        self.add(cx);
        let field = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(4)
                .placeholder(match target {
                    Target::Line(_) => "Votre commentaire",
                    Target::Thread(_) => "Votre réponse",
                })
        });
        field.update(cx, |field, cx| field.focus(window, cx));
        self.writing = Some((target, field));
        self.tab = Tab::File;
        cx.notify();
    }

    /// Range dans l'avis ce qu'on écrivait. Rien ne part.
    fn add(&mut self, cx: &mut App) {
        let Some((target, field)) = self.writing.take() else {
            return;
        };
        let text = field.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        match target {
            Target::Line(comment) => self.draft.comments.push(Comment { text, ..comment }),
            Target::Thread(thread) => self.draft.replies.push(Reply { thread, text }),
        }
        self.keep(cx);
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add(cx);
        let Some(reading) = self.reading.clone().filter(|_| !self.sending) else {
            return;
        };
        self.sending = true;
        self.notice = None;
        let (root, draft, verdict) = (self.root.clone(), self.written(cx), self.verdict);
        let store = self.store.clone();
        let done = cx.background_spawn(async move {
            github::avis::send(&root, &reading, &draft, verdict)?;
            // Tout de suite : même si la relecture s'est fermée, il ne doit pas repartir.
            store
                .and_then(|store| Draft::default().save(&store, &reading.address))
                .ok();
            Ok::<(), String>(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            this.update_in(cx, |this, window, cx| {
                this.sending = false;
                this.sent(done, window, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Prépare la demande à l'agent. Rien ne part : elle se relit d'abord dans l'atelier.
    fn hand(&mut self, cx: &mut Context<Self>) {
        let Some(reading) = self.reading.clone().filter(|_| !self.preparing) else {
            return;
        };
        self.preparing = true;
        self.notice = None;
        let (root, chosen) = (self.root.clone(), self.chosen.clone());
        let brief = cx.background_spawn(async move { corriger::brief(&root, &reading, &chosen) });
        cx.spawn(async move |this, cx| {
            let brief = brief.await;
            this.update(cx, |this, cx| {
                this.preparing = false;
                match brief {
                    Ok(brief) => cx.emit(PullEvent::Hand(Box::new(brief))),
                    Err(error) => this.notice = Some(format!("Demande non préparée : {error}.")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn sent(&mut self, done: Result<(), String>, window: &mut Window, cx: &mut Context<Self>) {
        match done {
            Ok(()) => {
                self.draft = Draft::default();
                self.kept = Draft::default();
                self.verdict = Verdict::Comment;
                self.body
                    .update(cx, |field, cx| field.set_value("", window, cx));
                self.tab = Tab::Talk;
                cx.emit(PullEvent::Sent(self.number));
                self.load(window, cx);
            }
            Err(error) => {
                cx.emit(PullEvent::Failed(error.clone()));
                self.notice = Some(format!("Rien n'est parti : {error}."));
            }
        }
        cx.notify();
    }

    /// Montre le fichier d'une discussion, à sa ligne.
    fn go(&mut self, path: &str, side: Side, line: Option<usize>, cx: &mut Context<Self>) {
        let found = (self.reading.iter().flat_map(|r| &r.changes)).position(|c| c.path == path);
        let Some(ix) = found else {
            return;
        };
        self.select(ix);
        self.tab = Tab::File;
        let row = self.rows.iter().position(|row| {
            self.line(*row)
                .is_some_and(|(s, l)| s == side && Some(l.number) == line)
        });
        if let Some(row) = row {
            self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
        cx.notify();
    }

    fn line(&self, row: Row) -> Option<(Side, &rsdev_core::atelier::relecture::Shown)> {
        let Row::Line(block, line) = row else {
            return None;
        };
        let line = self.change()?.blocks.get(block)?.lines.get(line)?;
        Some((Side::of(line.mark), line))
    }

    /// Les discussions d'un fichier.
    fn threads<'a>(&'a self, path: &'a str) -> impl Iterator<Item = &'a Thread> {
        (self.reading.iter().flat_map(|r| &r.threads)).filter(move |t| t.path == path)
    }

    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(change) = self.change() else {
            return div().into_any_element();
        };
        let Some((side, line)) = self.line(self.rows[ix]) else {
            let Row::Head(block) = self.rows[ix] else {
                return div().into_any_element();
            };
            return h_flex()
                .h(px(ROW))
                .min_w_full()
                .px_2()
                .bg(cx.theme().muted.opacity(0.5))
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!("Bloc {} sur {}", block + 1, change.blocks.len()))
                .into_any_element();
        };
        let number = line.number;
        let here = |path: &str, s: Side, n: Option<usize>| {
            path == change.path && s == side && n == Some(number)
        };
        let said = self
            .threads(&change.path)
            .any(|t| here(&t.path, t.side, t.line));
        let mine = (self.draft.comments.iter()).any(|c| here(&c.path, c.side, Some(c.line)));
        let target = Comment {
            path: change.path.clone(),
            side,
            line: number,
            code: line.text.clone(),
            text: String::new(),
        };
        let name = if said || mine {
            "message-square"
        } else {
            "plus"
        };
        let sign = icon(name).xsmall().text_color(if mine {
            cx.theme().warning
        } else {
            cx.theme().primary
        });
        lignes::line(line, cx)
            .id(("pull-line", ix))
            .group("pull-line")
            .relative()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(SharedString::from(format!("Commenter la ligne {number}")))
            // Le signe reste à gauche : une ligne très longue ne le pousse pas hors de vue.
            .child(
                div()
                    .absolute()
                    .left(px(6.))
                    .when(!said && !mine, |d| {
                        d.invisible().group_hover("pull-line", |d| d.visible())
                    })
                    .child(sign),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if said || mine {
                    // La discussion est déjà à droite : on y répond, ou on ajoute un commentaire depuis là.
                    this.tab = Tab::File;
                }
                this.write(Target::Line(target.clone()), window, cx);
            }))
            .into_any_element()
    }

    fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(text.into())
    }

    fn warn(text: String, cx: &App) -> Div {
        h_flex()
            .flex_shrink_0()
            .items_start()
            .gap_2()
            .p_2()
            .rounded(px(7.))
            .text_xs()
            .bg(cx.theme().warning.opacity(0.12))
            .child(icon("circle-alert").small().text_color(cx.theme().warning))
            .child(div().flex_1().min_w_0().child(text))
    }

    fn card(cx: &App) -> Div {
        v_flex()
            .flex_shrink_0()
            .p_2()
            .gap_2()
            .rounded(px(7.))
            .border_1()
            .border_color(cx.theme().border)
    }

    fn render_said(said: &Said, cx: &App) -> Div {
        let verdict = match said.verdict {
            Some(Verdict::Approve) => Some(("a approuvé", cx.theme().success)),
            Some(Verdict::Changes) => Some(("demande des changements", cx.theme().danger)),
            _ => None,
        };
        let link = if said.member {
            ""
        } else {
            " (hors du dépôt)"
        };
        v_flex()
            .gap_0p5()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .text_xs()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(said.author.clone()),
                    )
                    .children(verdict.map(|(text, color)| div().text_color(color).child(text)))
                    .child(Self::muted(
                        format!("{}{link}", github::day(&said.when)),
                        cx,
                    )),
            )
            .when(!said.text.is_empty(), |d| {
                d.child(div().text_sm().child(said.text.clone()))
            })
    }

    fn render_writing(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (_, field) = self.writing.as_ref()?;
        Some(
            v_flex()
                .gap_2()
                .child(Textarea::new(field).aria_label("Votre texte"))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("pull-add")
                                .label("Ajouter à mon avis")
                                .small()
                                .primary()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.add(cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("pull-cancel")
                                .label("Annuler")
                                .small()
                                .ghost()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.writing = None;
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }

    /// Un texte prêt à partir, qu'on peut encore retirer.
    fn render_ready(
        &self,
        id: (&'static str, usize),
        text: &str,
        cx: &mut Context<Self>,
        remove: impl Fn(&mut Draft) + 'static,
    ) -> Div {
        h_flex()
            .items_start()
            .gap_1()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().warning)
                            .child("Vous, pas encore envoyé"),
                    )
                    .child(div().text_sm().child(text.to_owned())),
            )
            .child(
                Button::new(id)
                    .icon(icon("x"))
                    .xsmall()
                    .ghost()
                    .tooltip("Retirer")
                    .disabled(self.sending)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        remove(&mut this.draft);
                        this.keep(cx);
                        cx.notify();
                    })),
            )
    }

    fn render_thread(&self, ix: usize, thread: &Thread, cx: &mut Context<Self>) -> Div {
        let state = match (thread.resolved, thread.outdated) {
            (true, _) => ", réglée",
            (_, true) => ", sur une ancienne version",
            _ => "",
        };
        let place = match (thread.line, thread.outdated) {
            (Some(line), _) => format!("Ligne {line}{state}"),
            (None, true) => format!("Ligne disparue{state}"),
            (None, false) => format!("Tout le fichier{state}"),
        };
        let writing = (self.writing.as_ref())
            .is_some_and(|(target, _)| *target == Target::Thread(thread.id.clone()));
        let replies = (self.draft.replies.iter().enumerate())
            .filter(|(_, reply)| reply.thread == thread.id)
            .map(|(ix, reply)| {
                self.render_ready(("pull-reply-remove", ix), &reply.text, cx, move |draft| {
                    draft.replies.remove(ix);
                })
            })
            .collect::<Vec<_>>();
        let (id, path, side, line) = (
            thread.id.clone(),
            thread.path.clone(),
            thread.side,
            thread.line,
        );
        Self::card(cx)
            .child(
                Self::muted(place, cx)
                    .id(("pull-thread", ix))
                    .when(line.is_some(), |d| {
                        d.cursor_pointer().on_click(
                            cx.listener(move |this, _, _, cx| this.go(&path, side, line, cx)),
                        )
                    }),
            )
            .when(line.is_none() && !thread.code.is_empty(), |d| {
                d.child(
                    div()
                        .id(("pull-code", ix))
                        .overflow_x_scroll()
                        .font_family(MONO)
                        .text_xs()
                        .whitespace_nowrap()
                        .text_color(cx.theme().muted_foreground)
                        .child(thread.code.clone()),
                )
            })
            .children(thread.said.iter().map(|said| Self::render_said(said, cx)))
            .children(replies)
            .when(writing, |d| d.children(self.render_writing(cx)))
            .when(!writing && thread.open, |d| {
                d.child(
                    h_flex().child(
                        Button::new(("pull-reply", ix))
                            .label("Répondre")
                            .xsmall()
                            .outline()
                            .disabled(self.sending)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.write(Target::Thread(id.clone()), window, cx)
                            })),
                    ),
                )
            })
    }

    fn render_comment(&self, ix: usize, named: bool, cx: &mut Context<Self>) -> Div {
        let comment = &self.draft.comments[ix];
        let (path, side, line) = (comment.path.clone(), comment.side, comment.line);
        let place = if named {
            format!("{path}, ligne {line}")
        } else {
            format!("Ligne {line}")
        };
        let ready = self.render_ready(("pull-comment-remove", ix), &comment.text, cx, move |d| {
            d.comments.remove(ix);
        });
        Self::card(cx)
            .child(
                Self::muted(place, cx)
                    .id(("pull-comment", ix))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.go(&path, side, Some(line), cx)),
                    ),
            )
            .child(ready)
    }

    fn render_file_talk(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(path) = self.change().map(|c| c.path.clone()) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        if let Some((Target::Line(comment), _)) = &self.writing {
            let place = Self::muted(format!("Ligne {}", comment.line), cx);
            found.push(
                Self::card(cx)
                    .child(place)
                    .children(self.render_writing(cx))
                    .into_any_element(),
            );
        }
        for ix in 0..self.draft.comments.len() {
            if self.draft.comments[ix].path == path {
                found.push(self.render_comment(ix, false, cx).into_any_element());
            }
        }
        for (ix, thread) in self.threads(&path).enumerate() {
            found.push(self.render_thread(ix, thread, cx).into_any_element());
        }
        if found.is_empty() {
            found.push(
                Self::muted("Cliquez sur une ligne pour la commenter.", cx).into_any_element(),
            );
        }
        found
    }

    fn render_talk(&self, reading: &Reading, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut found = Vec::new();
        if reading.cut {
            found.push(
                Self::warn(
                    "Conversation très longue : tout n'est pas montré ici. Le reste est sur GitHub.".into(),
                    cx,
                )
                .into_any_element(),
            );
        }
        found.push(
            div()
                .text_sm()
                .child(if reading.body.is_empty() {
                    "Sans description.".to_owned()
                } else {
                    reading.body.clone()
                })
                .into_any_element(),
        );
        found.extend((reading.talk.iter()).map(|s| {
            Self::card(cx)
                .child(Self::render_said(s, cx))
                .into_any_element()
        }));
        // Les discussions des fichiers que la pull request ne change plus n'ont pas d'autre place.
        let lost = (reading.threads.iter().enumerate())
            .filter(|(_, t)| !reading.changes.iter().any(|c| c.path == t.path));
        for (ix, thread) in lost {
            found.push(Self::muted(thread.path.clone(), cx).into_any_element());
            found.push(self.render_thread(1000 + ix, thread, cx).into_any_element());
        }
        found
    }

    fn render_mine(&self, reading: &Reading, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut found: Vec<AnyElement> = (0..self.draft.comments.len())
            .map(|ix| self.render_comment(ix, true, cx).into_any_element())
            .collect();
        for (ix, reply) in self.draft.replies.iter().enumerate() {
            let thread = reading.threads.iter().find(|t| t.id == reply.thread);
            let place = thread.map_or(String::new(), |t| match t.said.first() {
                Some(said) => format!("{}, réponse à {}", t.path, said.author),
                None => t.path.clone(),
            });
            let ready = self.render_ready(("pull-mine-reply", ix), &reply.text, cx, move |d| {
                d.replies.remove(ix);
            });
            let card = Self::card(cx).child(Self::muted(place, cx)).child(ready);
            found.push(card.into_any_element());
        }
        found.push(
            Textarea::new(&self.body)
                .aria_label("Votre avis sur l'ensemble")
                .disabled(self.sending)
                .into_any_element(),
        );
        let choice = |id: &'static str, label: &'static str, verdict: Verdict| {
            Button::new(id)
                .label(label)
                .small()
                .ghost()
                .selected(self.verdict == verdict)
                .disabled(self.sending)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.verdict = verdict;
                    cx.notify();
                }))
        };
        found.push(if reading.mine {
            Self::muted(
                "C'est votre pull request : GitHub permet de la commenter, pas de l'approuver.",
                cx,
            )
            .into_any_element()
        } else {
            h_flex()
                .flex_wrap()
                .gap_1()
                .child(choice(
                    "pull-verdict-comment",
                    "Commenter",
                    Verdict::Comment,
                ))
                .child(choice(
                    "pull-verdict-approve",
                    "Approuver",
                    Verdict::Approve,
                ))
                .child(choice(
                    "pull-verdict-changes",
                    "Demander des changements",
                    Verdict::Changes,
                ))
                .into_any_element()
        });
        let empty = self.written(cx).is_empty() && self.verdict != Verdict::Approve;
        found.push(
            h_flex()
                .child(
                    Button::new("pull-send")
                        .label(match (self.sending, self.verdict) {
                            (true, _) => "Envoi…",
                            (_, Verdict::Comment) => "Envoyer mon avis",
                            (_, Verdict::Approve) => "Approuver la pull request",
                            (_, Verdict::Changes) => "Demander ces changements",
                        })
                        .small()
                        .primary()
                        .disabled(self.sending || self.loading || empty)
                        .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                )
                .into_any_element(),
        );
        found
    }

    fn render_fix(&self, reading: &Reading, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if let Some(why) = &reading.locked {
            return vec![
                Self::muted(format!("Pas de correction possible : {why}."), cx).into_any_element(),
            ];
        }
        let mut found = vec![
            Self::muted(
                "L'agent part du code de cette pull request, dans une copie. Vous relisez ses corrections, puis Kiln les y ajoute.",
                cx,
            )
            .into_any_element(),
        ];
        if reading.pending {
            found.push(
                Self::warn(
                    "Des contrôles tournent encore : actualisez à la fin pour voir leurs échecs."
                        .into(),
                    cx,
                )
                .into_any_element(),
            );
        }
        let items = corriger::items(reading);
        if items.is_empty() {
            found.push(
                Self::muted("Aucun contrôle en échec, aucune discussion ouverte.", cx)
                    .into_any_element(),
            );
            return found;
        }
        for (ix, (item, _)) in items.into_iter().enumerate() {
            let outside = |said: &Said| {
                if said.member {
                    ""
                } else {
                    " (hors du dépôt)"
                }
            };
            let (name, text) = match &item {
                Item::Check(ix) => {
                    let failure = &reading.failures[*ix];
                    let line = failure.detail.lines().next().unwrap_or("Contrôle en échec");
                    (failure.name.clone(), line.to_owned())
                }
                Item::Thread(id) => {
                    let Some(thread) = reading.threads.iter().find(|t| t.id == *id) else {
                        continue;
                    };
                    let place = match thread.line {
                        Some(line) => format!("{}, ligne {line}", thread.path),
                        None => thread.path.clone(),
                    };
                    let said = &thread.said[0];
                    let more = match thread.said.len() {
                        1 => String::new(),
                        2 => " (1 réponse)".to_owned(),
                        n => format!(" ({} réponses)", n - 1),
                    };
                    (
                        place,
                        format!("{}{} : {}{more}", said.author, outside(said), said.text),
                    )
                }
                Item::Talk(ix) => {
                    let said = &reading.talk[*ix];
                    (
                        format!("{}{}", said.author, outside(said)),
                        said.text.clone(),
                    )
                }
            };
            let failed = matches!(item, Item::Check(_));
            let checked = self.chosen.contains(&item);
            found.push(
                Self::card(cx)
                    .child(
                        Checkbox::new(("pull-fix", ix))
                            .label(name)
                            .checked(checked)
                            .disabled(self.preparing)
                            .on_click(cx.listener(move |this, keep: &bool, _, cx| {
                                if *keep {
                                    this.chosen.insert(item.clone());
                                } else {
                                    this.chosen.remove(&item);
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_sm()
                            .line_clamp(4)
                            .when(failed, |d| d.text_color(cx.theme().danger))
                            .child(text),
                    )
                    .into_any_element(),
            );
        }
        found.push(
            h_flex()
                .child(
                    Button::new("pull-hand")
                        .label(if self.preparing {
                            "Lecture des journaux…"
                        } else {
                            "Préparer la tâche"
                        })
                        .small()
                        .primary()
                        .disabled(self.preparing || self.loading || self.chosen.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.hand(cx))),
                )
                .into_any_element(),
        );
        found
    }

    fn render_side(&self, reading: &Reading, cx: &mut Context<Self>) -> impl IntoElement {
        let path = self.change().map(|c| c.path.clone()).unwrap_or_default();
        let here = self.threads(&path).count()
            + (self.draft.comments.iter())
                .filter(|c| c.path == path)
                .count();
        let mine = self.draft.comments.len() + self.draft.replies.len();
        let fixes = self.chosen.len();
        let tab = |id: &'static str, label: String, tab: Tab, cx: &mut Context<Self>| {
            section_tab(id, label, self.tab == tab, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    // Ce qu'on écrivait rejoint l'avis : il se voit avant de partir.
                    if tab == Tab::Mine {
                        this.add(cx);
                    }
                    this.tab = tab;
                    cx.notify();
                },
            ))
        };
        let content = match self.tab {
            Tab::File => self.render_file_talk(cx),
            Tab::Talk => self.render_talk(reading, cx),
            Tab::Mine => self.render_mine(reading, cx),
            Tab::Fix => self.render_fix(reading, cx),
        };
        v_flex()
            .flex_shrink_0()
            .w(px(360.))
            .h_full()
            .border_l_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .flex_shrink_0()
                    .px_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(tab(
                        "pull-tab-talk",
                        format!("Discussion ({})", reading.talk.len()),
                        Tab::Talk,
                        cx,
                    ))
                    .child(tab(
                        "pull-tab-file",
                        format!("Fichier ({here})"),
                        Tab::File,
                        cx,
                    ))
                    .child(tab(
                        "pull-tab-mine",
                        format!("Mon avis ({mine})"),
                        Tab::Mine,
                        cx,
                    ))
                    .child(tab(
                        "pull-tab-fix",
                        format!("Corriger ({fixes})"),
                        Tab::Fix,
                        cx,
                    )),
            )
            .children(
                (self.notice.clone()).map(|text| div().p_3().pb_0().child(Self::warn(text, cx))),
            )
            .child(
                v_flex()
                    .id("pull-side")
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .gap_3()
                    .overflow_y_scroll()
                    .children(content),
            )
    }

    fn render_change(&self, change: &Change, cx: &mut Context<Self>) -> impl IntoElement {
        let note = match change.kind {
            Kind::Unsupported => Some("Un lien ou un sous-module : rien à montrer."),
            _ if !change.blocks.is_empty() => None,
            Kind::Modified if change.from.is_some() => Some("Renommé, sans autre changement."),
            _ => Some(
                "Fichier vide, binaire ou trop gros pour être montré, ou dont seuls les droits changent.",
            ),
        };
        let mut warnings = Vec::new();
        if change.hides_characters() {
            warnings.push(
                "Des lignes ajoutées contiennent des caractères invisibles, ou qui changent l'ordre de lecture : le code n'est peut-être pas ce qu'il paraît.",
            );
        }
        if change.becomes_executable() {
            warnings.push("Ce fichier devient exécutable.");
        }
        let list = uniform_list(
            "pull-lines",
            self.rows.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range.map(|ix| this.render_row(ix, cx)).collect::<Vec<_>>()
            }),
        )
        .with_width_from_item(Some(self.widest))
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .track_scroll(&self.scroll)
        .size_full();
        let name = match &change.from {
            Some(from) => format!("{from} → {}", change.path),
            None => change.path.clone(),
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .h(px(40.))
                    .px_3()
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(name)),
            )
            .children(
                (warnings.into_iter())
                    .map(|text| div().px_3().pb_2().child(Self::warn(text.into(), cx))),
            )
            .children(note.map(|note| Self::muted(note, cx).px_3()))
            .child(div().flex_1().min_h_0().child(list))
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self
            .reading
            .as_ref()
            .map_or(String::new(), |r| r.title.clone());
        let detail = self.reading.as_ref().map(|r| {
            let (added, removed) = (r.changes.iter().map(Change::counts))
                .fold((0, 0), |(a, d), (x, y)| (a + x, d + y));
            let link = if r.member { "" } else { " (hors du dépôt)" };
            let draft = if r.draft { "brouillon, " } else { "" };
            let files = match r.changes.len() {
                1 => "1 fichier".to_owned(),
                n => format!("{n} fichiers"),
            };
            format!(
                "{draft}de {}{link}, {} vers {}, {files}, +{added} −{removed}",
                r.author, r.branch, r.base
            )
        });
        let url = self.url.clone();
        h_flex()
            .flex_shrink_0()
            .h(px(52.))
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(icon("git-pull-request"))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("#{} {title}", self.number)),
                    )
                    .child(Self::muted(detail.unwrap_or_default(), cx).truncate()),
            )
            .child(
                Button::new("pull-refresh")
                    .icon(icon("refresh-cw"))
                    .tooltip("Actualiser")
                    .small()
                    .ghost()
                    .disabled(self.loading || self.sending)
                    .on_click(cx.listener(|this, _, window, cx| this.load(window, cx))),
            )
            .child(
                Button::new("pull-open")
                    .icon(icon("external-link"))
                    .tooltip("Ouvrir sur GitHub")
                    .small()
                    .ghost()
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
            )
            .child(
                Button::new("pull-close")
                    .label("Fermer")
                    .small()
                    .ghost()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PullEvent::Close))),
            )
    }

    fn render_files(&self, reading: &Reading, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = reading.changes.iter().enumerate().map(|(ix, change)| {
            let open = self.threads(&change.path).any(|t| !t.resolved);
            let mine = self.draft.comments.iter().any(|c| c.path == change.path);
            let sign = (open || mine).then(|| {
                icon("message-square").xsmall().text_color(if mine {
                    cx.theme().warning
                } else {
                    cx.theme().primary
                })
            });
            lignes::file(ix, change, ix == self.selected, sign, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.select(ix);
                    this.tab = Tab::File;
                    cx.notify();
                },
            ))
        });
        v_flex()
            .id("pull-files")
            .flex_shrink_0()
            .w(px(280.))
            .h_full()
            .p_2()
            .gap_0p5()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(cx.theme().border)
            .children(rows)
    }
}

impl Render for PullView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let failed = self.error.clone().map(|error| {
            empty_state("git-pull-request", "Pull request illisible", error, cx).into_any_element()
        });
        let body = match self.reading.clone() {
            _ if let Some(failed) = failed => failed,
            None => empty_state(
                "clock",
                "Lecture…",
                "Kiln va chercher la pull request sur GitHub, sans changer de branche.",
                cx,
            )
            .into_any_element(),
            Some(reading) => h_flex()
                .flex_1()
                .min_h_0()
                .items_start()
                .child(self.render_files(&reading, cx))
                .child(match self.change().cloned() {
                    Some(change) => self.render_change(&change, cx).into_any_element(),
                    None => div().flex_1().into_any_element(),
                })
                .child(self.render_side(&reading, cx))
                .into_any_element(),
        };
        v_flex()
            .size_full()
            .child(self.render_header(cx))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    // Pas de `super::*` : il ramènerait la macro `test` de GPUI, que `#[test]` appellerait en boucle.
    use super::{Draft, PullView, Reading, Side, Tab, Target, Thread, Verdict};
    use gpui_kit::TestAppContext;
    use rsdev_core::{
        atelier::Workcopy,
        github::avis::{Address, Comment},
        platform,
    };
    use std::{fs, path::Path};

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}");
    }

    #[gpui_kit::test]
    fn an_opinion_is_prepared_kept_and_cleared(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let temp = tempfile::tempdir().unwrap();
        let dir = platform::canonical(temp.path()).unwrap();
        let (root, store) = (dir.join("projet"), dir.join("avis"));
        fs::create_dir(&root).unwrap();
        fs::create_dir(&store).unwrap();
        fs::write(root.join("a.txt"), "un\ndeux\ntrois\n").unwrap();
        git(&root, &["init", "-q"]);
        git(&root, &["add", "."]);
        git(&root, &["commit", "-qm", "un"]);
        let copy = Workcopy::create(&root, &dir.join("tache")).unwrap();
        fs::write(copy.dir.join("a.txt"), "un\ndeux\nTROIS\n").unwrap();
        let address = Address::parse("https://github.com/a/b/pull/7").unwrap();
        let reading = Reading {
            id: "PR".into(),
            address: address.clone(),
            title: "Total".into(),
            author: "lea".into(),
            member: false,
            mine: false,
            draft: false,
            base: "main".into(),
            branch: "total".into(),
            head: "0".into(),
            body: String::new(),
            talk: Vec::new(),
            threads: vec![Thread {
                id: "T".into(),
                path: "a.txt".into(),
                side: Side::New,
                line: Some(3),
                code: String::new(),
                resolved: false,
                outdated: false,
                open: true,
                said: Vec::new(),
            }],
            cut: false,
            failures: Vec::new(),
            pending: false,
            locked: None,
            changes: copy.changes().unwrap(),
        };
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut view = PullView::new(root, String::new(), 7, window, cx);
            view.store = Ok(store.clone());
            view
        });
        let kept = || Draft::load(&store, &address);
        view.update_in(cx, |view, window, cx| {
            view.show(reading.clone(), Draft::default(), window, cx);
            let type_in = |view: &PullView, text: &str, window: &mut _, cx: &mut _| {
                let field = view.writing.as_ref().unwrap().1.clone();
                field.update(cx, |field, cx| field.set_value(text.to_owned(), window, cx));
            };
            let (side, line) = view.line(view.rows[4]).unwrap();
            let comment = Comment {
                path: "a.txt".into(),
                side,
                line: line.number,
                code: line.text.clone(),
                text: String::new(),
            };
            assert_eq!(
                (side, line.number, line.text.as_str()),
                (Side::New, 3, "TROIS")
            );
            view.write(Target::Line(comment), window, cx);
            type_in(view, "En minuscules", window, cx);
            // Répondre ailleurs garde ce qu'on écrivait ; un texte vide ne compte pas.
            view.write(Target::Thread("T".into()), window, cx);
            assert_eq!(kept().comments[0].text, "En minuscules");
            view.add(cx);
            assert!(view.draft.replies.is_empty());
            view.write(Target::Thread("T".into()), window, cx);
            type_in(view, "Oui", window, cx);
            view.add(cx);
            view.verdict = Verdict::Changes;
            view.body
                .update(cx, |field, cx| field.set_value("Presque", window, cx));
        });
        cx.run_until_parked();
        let ready = kept();
        assert_eq!((ready.body.as_str(), ready.replies.len()), ("Presque", 1));

        // Un échec ne perd rien ; la pull request qui change déplace ce qui n'a plus de ligne.
        view.update_in(cx, |view, window, cx| {
            view.sent(Err("coupé".into()), window, cx);
            assert_eq!(view.written(cx), ready);
            let mut changed = reading.clone();
            changed.changes.clear();
            changed.mine = true;
            view.show(changed, Draft::default(), window, cx);
            assert!(view.notice.is_some() && view.tab == Tab::Mine);
            assert!(
                view.verdict == Verdict::Comment,
                "on n'approuve pas la sienne"
            );
        });
        cx.run_until_parked();
        let moved = kept();
        assert_eq!(moved.body, "Presque\n\na.txt, ligne 3 : En minuscules");
        assert!(moved.comments.is_empty() && moved.replies.len() == 1);
    }
}
