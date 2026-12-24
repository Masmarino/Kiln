//! La relecture d'une tâche de l'atelier : les fichiers à gauche, leurs blocs à droite, à reprendre ou à refuser.

use std::path::PathBuf;

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Textarea, TextareaState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rsdev_core::atelier::{
    Workcopy,
    relecture::{
        Change, Kind, Mark, Taken, Undo, Written,
        demande::{Job, Pull},
    },
    taches::{Record, Remark},
};
use rsdev_core::github::issue::Source;

use crate::{
    appearance::{MONO, file_badge, icon},
    widgets::{empty_state, lit},
};

mod demande;

const ROW: f32 = 24.;

/// Des changements visés, tels qu'ils étaient affichés au moment du clic.
#[derive(Debug, Clone)]
pub struct Pick {
    parts: Vec<(Change, Option<Vec<usize>>)>,
    /// En cas de désaccord, écrire les deux versions avec des marques.
    mark: bool,
}

pub enum ReviewEvent {
    /// À reprendre dans le projet : ce qui est ouvert doit être enregistré d'abord.
    Take(Pick),
    /// Des fichiers du projet ont été écrits.
    Written(Vec<Written>),
    /// Ouvrir ce fichier du projet, qui porte des marques de conflit.
    Open(String),
    /// Ce qu'il reste à relire a changé.
    Changed,
    /// Les remarques à garder avec la tâche.
    Remarks(Vec<Remark>),
    /// Renvoyer l'agent au travail avec elles.
    Send,
    /// Envoyer dans une pull request.
    Publish(Box<Job>),
    Failed(String),
    Close,
}

/// Une ligne de la liste.
#[derive(Clone, Copy)]
enum Row {
    Head(usize),
    Line(usize, usize),
}

/// Ce que le projet n'a pas laissé passer.
struct Clash {
    pick: Pick,
    path: String,
    markable: bool,
}

pub struct ReviewView {
    root: PathBuf,
    copy: Workcopy,
    title: String,
    /// Ce qu'ont dit les contrôles, et si c'est inquiétant.
    note: Option<(String, bool)>,
    changes: Option<Vec<Change>>,
    selected: usize,
    rows: Vec<Row>,
    widest: usize,
    /// Les gestes faits ici, le dernier à la fin ; vrai quand c'est le projet qui a changé.
    undos: Vec<(Undo, bool)>,
    clashes: Vec<Clash>,
    working: bool,
    remarks: Vec<Remark>,
    /// La remarque en cours d'écriture : son bloc, et son champ.
    draft: Option<(Remark, Entity<TextareaState>)>,
    scroll: UniformListScrollHandle,
    /// La pull request déjà faite, et celle qu'on prépare.
    pull: Option<Pull>,
    proposal: Option<demande::Proposal>,
    /// L'issue d'où vient la tâche : la pull request la citera.
    issue: Option<Source>,
    /// Le résumé de l'agent, proposé comme texte.
    conclusion: String,
}

impl EventEmitter<ReviewEvent> for ReviewView {}

fn borrowed(pick: &Pick) -> Vec<(&Change, Option<&[usize]>)> {
    (pick.parts.iter())
        .map(|(change, part)| (change, part.as_deref()))
        .collect()
}

impl ReviewView {
    pub fn new(copy: Workcopy, record: &Record, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            root: record.project.clone(),
            copy,
            title: record.title(),
            note: (record.checks.as_ref()).map(|c| (c.summary(), c.worrying())),
            changes: None,
            selected: 0,
            rows: Vec::new(),
            widest: 0,
            undos: Vec::new(),
            clashes: Vec::new(),
            working: false,
            remarks: record.remarks.clone(),
            draft: None,
            scroll: UniformListScrollHandle::new(),
            pull: record.pull.clone(),
            proposal: None,
            issue: record.issue.clone(),
            conclusion: record.conclusion().to_owned(),
        };
        view.reload(cx);
        view
    }

    /// Relit la copie, hors du fil de l'interface.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.working = true;
        let copy = self.copy.clone();
        let read = cx.background_spawn(async move { copy.changes() });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                this.working = false;
                match read {
                    Ok(changes) => this.show(changes),
                    Err(error) => cx.emit(ReviewEvent::Failed(error)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Affiche ces changements en restant sur le même fichier, sinon sur celui qui a pris sa place.
    fn show(&mut self, changes: Vec<Change>) {
        let path = (self.changes.as_ref())
            .and_then(|c| c.get(self.selected))
            .map(|c| c.path.clone());
        let ix = path
            .and_then(|path| changes.iter().position(|c| c.path == path))
            .unwrap_or(self.selected.min(changes.len().saturating_sub(1)));
        (self.clashes).retain(|c| changes.iter().any(|change| change.path == c.path));
        self.changes = Some(changes);
        self.leave_out();
        self.select(ix);
    }

    fn select(&mut self, ix: usize) {
        if ix != self.selected {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        self.selected = ix;
        self.rows.clear();
        let Some(change) = self.changes.as_ref().and_then(|c| c.get(ix)) else {
            return;
        };
        let mut longest = 0;
        self.widest = 0;
        for (block, content) in change.blocks.iter().enumerate() {
            self.rows.push(Row::Head(block));
            for (line, shown) in content.lines.iter().enumerate() {
                let length = shown.text.chars().count();
                if length > longest {
                    (longest, self.widest) = (length, self.rows.len());
                }
                self.rows.push(Row::Line(block, line));
            }
        }
    }

    fn current(&self) -> Option<&Change> {
        self.changes.as_ref()?.get(self.selected)
    }

    fn pick(&self, part: Option<Vec<usize>>) -> Option<Pick> {
        Some(Pick {
            parts: vec![(self.current()?.clone(), part)],
            mark: false,
        })
    }

    /// Tout, sauf ce que Kiln ne reprend pas.
    fn everything(&self) -> Pick {
        let parts = (self.changes.iter().flatten())
            .filter(|c| c.kind != Kind::Unsupported)
            .map(|c| (c.clone(), None))
            .collect();
        Pick { parts, mark: false }
    }

    /// Reprend dans le projet, dont les fichiers ouverts viennent d'être enregistrés.
    pub fn take(&mut self, pick: Pick, cx: &mut Context<Self>) {
        if self.working {
            return;
        }
        self.working = true;
        let (copy, root, job) = (self.copy.clone(), self.root.clone(), pick.clone());
        let done = cx.background_spawn(async move { copy.take(&root, &borrowed(&job), job.mark) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |this, cx| this.taken(pick, done, cx)).ok();
        })
        .detach();
        cx.notify();
    }

    fn taken(&mut self, pick: Pick, done: Result<Taken, String>, cx: &mut Context<Self>) {
        self.working = false;
        let taken = match done {
            Ok(taken) => taken,
            Err(error) => {
                cx.notify();
                return cx.emit(ReviewEvent::Failed(error));
            }
        };
        (self.clashes).retain(|c| !pick.parts.iter().any(|(change, _)| change.path == c.path));
        for clash in taken.clashes {
            let parts = (pick.parts.iter())
                .filter(|(change, _)| change.path == clash.path)
                .cloned()
                .collect();
            self.clashes.push(Clash {
                pick: Pick { parts, mark: true },
                path: clash.path,
                markable: clash.markable,
            });
        }
        if let Some(clash) = self.clashes.first()
            && let Some(ix) = (self.changes.iter().flatten()).position(|c| c.path == clash.path)
        {
            self.select(ix);
        }
        if let Some(undo) = taken.undo {
            cx.emit(ReviewEvent::Written(undo.files.clone()));
            cx.emit(ReviewEvent::Changed);
            // En dernier : ouvrir le fichier referme la relecture.
            if pick.mark {
                cx.emit(ReviewEvent::Open(undo.files[0].path.clone()));
            }
            self.undos.push((undo, true));
        }
        self.reload(cx);
    }

    fn refuse(&mut self, pick: Pick, cx: &mut Context<Self>) {
        self.working = true;
        let copy = self.copy.clone();
        let done = cx.background_spawn(async move { copy.refuse(&borrowed(&pick)) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |this, cx| {
                match done {
                    Ok(undo) => {
                        this.undos.push((undo, false));
                        cx.emit(ReviewEvent::Changed);
                    }
                    Err(error) => cx.emit(ReviewEvent::Failed(error)),
                }
                this.reload(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        let Some((undo, project)) = self.undos.pop() else {
            return;
        };
        self.working = true;
        let copy = self.copy.clone();
        let done = cx.background_spawn(async move { (copy.undo(&undo), undo) });
        cx.spawn(async move |this, cx| {
            let (done, undo) = done.await;
            this.update(cx, |this, cx| {
                match done {
                    Ok(()) => {
                        if project {
                            cx.emit(ReviewEvent::Written(undo.files));
                        }
                        cx.emit(ReviewEvent::Changed);
                    }
                    Err(error) => {
                        // On peut remettre le fichier comme il était, puis annuler de nouveau.
                        this.undos.push((undo, project));
                        cx.emit(ReviewEvent::Failed(error));
                    }
                }
                this.reload(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Ouvre une remarque sur ce bloc du fichier montré.
    fn remark(&mut self, block: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(change) = self.current() else {
            return;
        };
        let Some((line, code)) = change.blocks.get(block).map(|b| b.quote()) else {
            return;
        };
        let remark = Remark {
            path: change.path.clone(),
            line,
            code,
            text: String::new(),
        };
        let field = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder("Ce qu'il faut changer ici")
        });
        field.update(cx, |field, cx| field.focus(window, cx));
        self.draft = Some((remark, field));
        cx.notify();
    }

    fn add_remark(&mut self, cx: &mut Context<Self>) {
        let Some((mut remark, field)) = self.draft.take() else {
            return;
        };
        remark.text = field.read(cx).value().trim().to_owned();
        if !remark.text.is_empty() {
            self.remarks.push(remark);
            cx.emit(ReviewEvent::Remarks(self.remarks.clone()));
        }
        cx.notify();
    }

    fn render_draft(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (remark, field) = self.draft.as_ref()?;
        Some(
            v_flex()
                .flex_shrink_0()
                .p_3()
                .gap_2()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(div().text_sm().child(format!(
                    "Remarque sur {}, ligne {}",
                    remark.path, remark.line
                )))
                .child(Textarea::new(field).aria_label("Votre remarque"))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("remark-add")
                                .label("Ajouter la remarque")
                                .small()
                                .primary()
                                .on_click(cx.listener(|this, _, _, cx| this.add_remark(cx))),
                        )
                        .child(
                            Button::new("remark-cancel")
                                .label("Annuler")
                                .small()
                                .ghost()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.draft = None;
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }

    /// Les remarques écrites, sous la liste des fichiers.
    fn render_remarks(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.remarks.is_empty() {
            return None;
        }
        let rows = self.remarks.iter().enumerate().map(|(ix, remark)| {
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
                                .truncate()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("{}, ligne {}", remark.path, remark.line)),
                        )
                        .child(div().text_sm().child(remark.text.clone())),
                )
                .child(
                    Button::new(("remark-remove", ix))
                        .icon(icon("x"))
                        .xsmall()
                        .ghost()
                        .tooltip("Retirer cette remarque")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.remarks.remove(ix);
                            cx.emit(ReviewEvent::Remarks(this.remarks.clone()));
                            cx.notify();
                        })),
                )
        });
        Some(
            v_flex()
                .mt_3()
                .px_2()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Remarques pour l'agent"),
                )
                .children(rows)
                .child(
                    h_flex().child(
                        Button::new("remark-send")
                            .label("Renvoyer à l'agent")
                            .small()
                            .primary()
                            .disabled(self.working || self.draft.is_some())
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ReviewEvent::Send))),
                    ),
                ),
        )
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let changes = self.changes.as_deref().unwrap_or_default();
        let (added, removed) =
            (changes.iter().map(Change::counts)).fold((0, 0), |(a, r), (x, y)| (a + x, r + y));
        let left = match (&self.changes, changes.len()) {
            (None, _) => "Lecture des changements…".to_owned(),
            (_, 0) => "Tout est relu".to_owned(),
            (_, 1) => format!("1 fichier à relire, +{added} −{removed}"),
            (_, n) => format!("{n} fichiers à relire, +{added} −{removed}"),
        };
        let proposing = self.proposal.is_some();
        let idle = self.working || self.everything().parts.is_empty();
        h_flex()
            .flex_shrink_0()
            .h(px(52.))
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(icon("anvil"))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.title.clone()),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(left)
                            .children(self.note.clone().map(|(note, worrying)| {
                                div()
                                    .truncate()
                                    .when(worrying, |d| d.text_color(cx.theme().warning))
                                    .child(format!("Contrôles : {note}"))
                            })),
                    ),
            )
            .children(self.render_pull_buttons(cx))
            .when(!self.undos.is_empty() && !proposing, |d| {
                d.child(
                    Button::new("review-undo")
                        .label("Annuler le dernier geste")
                        .small()
                        .ghost()
                        .disabled(self.working)
                        .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
                )
            })
            .when(!changes.is_empty() && !proposing, |d| {
                d.child(
                    Button::new("review-refuse-all")
                        .label("Tout refuser")
                        .small()
                        .outline()
                        .disabled(idle)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let all = this.everything();
                            this.refuse(all, cx);
                        })),
                )
                .child(
                    Button::new("review-take-all")
                        .label("Tout reprendre")
                        .small()
                        .primary()
                        .disabled(idle)
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.emit(ReviewEvent::Take(this.everything()))
                        })),
                )
            })
            .child(
                Button::new("review-close")
                    .label("Fermer")
                    .small()
                    .ghost()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ReviewEvent::Close))),
            )
    }

    fn render_files(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self
            .changes
            .iter()
            .flatten()
            .enumerate()
            .map(|(ix, change)| {
                let (dir, name) = change.path.rsplit_once('/').unwrap_or(("", &change.path));
                let (added, removed) = change.counts();
                let clash = self.clashes.iter().any(|c| c.path == change.path);
                let state = match change.kind {
                    Kind::New => "Nouveau",
                    Kind::Deleted => "Supprimé",
                    Kind::Unsupported => "Lien",
                    Kind::Modified => "",
                };
                h_flex()
                    .id(("review-file", ix))
                    .role(Role::Button)
                    .aria_label(SharedString::from(change.path.clone()))
                    .flex_shrink_0()
                    .px_2()
                    .h(px(32.))
                    .gap_2()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .text_sm()
                    .when(ix == self.selected, |d| d.bg(lit(cx)))
                    .when(ix != self.selected, |d| {
                        d.hover(|d| d.bg(cx.theme().accent))
                    })
                    .child(file_badge(name, cx))
                    .child(div().flex_shrink_0().child(name.to_owned()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(dir.to_owned()),
                    )
                    .when(clash, |d| {
                        d.child(icon("circle-alert").small().text_color(cx.theme().warning))
                    })
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_1()
                            .text_xs()
                            .when(!state.is_empty(), |d| {
                                d.child(div().text_color(cx.theme().muted_foreground).child(state))
                            })
                            .when(added > 0, |d| {
                                d.child(
                                    div()
                                        .text_color(cx.theme().success)
                                        .child(format!("+{added}")),
                                )
                            })
                            .when(removed > 0, |d| {
                                d.child(
                                    div()
                                        .text_color(cx.theme().danger)
                                        .child(format!("−{removed}")),
                                )
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select(ix);
                        cx.notify();
                    }))
            });
        v_flex()
            .id("review-files")
            .flex_shrink_0()
            .w(px(300.))
            .h_full()
            .p_2()
            .gap_0p5()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(cx.theme().border)
            .children(rows)
            .children(self.render_remarks(cx))
    }

    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(change) = self.current() else {
            return div().into_any_element();
        };
        let (block, line) = match self.rows[ix] {
            Row::Head(block) => (block, None),
            Row::Line(block, line) => (block, Some(line)),
        };
        let Some(line) = line.and_then(|l| change.blocks[block].lines.get(l)) else {
            if self.proposal.is_some() {
                return self.render_choice(change, block, cx);
            }
            // Les boutons sont à gauche : une ligne très longue ne les pousse pas hors de vue.
            return h_flex()
                .h(px(ROW))
                .min_w_full()
                .px_2()
                .gap_2()
                .bg(cx.theme().muted.opacity(0.5))
                .child(
                    Button::new(("take-block", block))
                        .label("Reprendre")
                        .xsmall()
                        .outline()
                        .disabled(self.working)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(pick) = this.pick(Some(vec![block])) {
                                cx.emit(ReviewEvent::Take(pick));
                            }
                        })),
                )
                .child(
                    Button::new(("refuse-block", block))
                        .label("Refuser")
                        .xsmall()
                        .ghost()
                        .disabled(self.working)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(pick) = this.pick(Some(vec![block])) {
                                this.refuse(pick, cx);
                            }
                        })),
                )
                .child(
                    Button::new(("remark-block", block))
                        .label("Commenter")
                        .xsmall()
                        .ghost()
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.remark(block, window, cx)),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("Bloc {} sur {}", block + 1, change.blocks.len())),
                )
                .into_any_element();
        };
        let (sign, color) = match line.mark {
            Mark::Same => (" ", None),
            Mark::Added => ("+", Some(cx.theme().success)),
            Mark::Removed => ("−", Some(cx.theme().danger)),
        };
        h_flex()
            .h(px(ROW))
            .min_w_full()
            .font_family(MONO)
            .text_sm()
            .whitespace_nowrap()
            .when_some(color, |d, color| d.bg(color.opacity(0.12)))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .w(px(56.))
                    .justify_end()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(line.number.to_string()),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .w(px(28.))
                    .justify_center()
                    .text_color(color.unwrap_or(cx.theme().muted_foreground))
                    .child(sign),
            )
            .child(div().pr_4().child(line.text.replace('\t', "    ")))
            .into_any_element()
    }

    fn render_clash(&self, change: &Change, cx: &mut Context<Self>) -> Option<Div> {
        let clash = self.clashes.iter().find(|c| c.path == change.path)?;
        let pick = clash.pick.clone();
        Some(
            h_flex()
                .flex_shrink_0()
                .px_3()
                .py_2()
                .gap_3()
                .text_sm()
                .bg(cx.theme().warning.opacity(0.12))
                .child(icon("circle-alert").text_color(cx.theme().warning))
                .child(div().flex_1().min_w_0().child(if clash.markable {
                    "Vous avez changé les mêmes lignes depuis le départ de la tâche. Rien n'a été écrit."
                } else {
                    "Ce fichier a changé ou disparu dans votre projet depuis le départ de la tâche. Rien n'a été écrit."
                }))
                .when(clash.markable, |d| {
                    d.child(
                        Button::new("review-mark")
                            .label("Écrire les deux versions et trancher")
                            .small()
                            .outline()
                            .disabled(self.working)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(ReviewEvent::Take(pick.clone()))
                            })),
                    )
                }),
        )
    }

    fn render_change(&self, change: &Change, cx: &mut Context<Self>) -> impl IntoElement {
        let supported = change.kind != Kind::Unsupported;
        let note = match change.kind {
            Kind::Unsupported => Some(
                "Un lien ou un sous-module : Kiln ne le reprend pas, il pourrait mener hors du projet.",
            ),
            _ if !change.blocks.is_empty() => None,
            _ if change.becomes_executable() => None,
            Kind::Deleted => Some("Fichier supprimé, sans texte à montrer."),
            Kind::New => {
                Some("Fichier vide, binaire ou trop gros pour être montré : il se prend en entier.")
            }
            Kind::Modified => Some(
                "Fichier binaire, trop gros, ou dont seuls les droits changent : il se prend en entier.",
            ),
        };
        let list = uniform_list(
            "review-lines",
            self.rows.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range.map(|ix| this.render_row(ix, cx)).collect::<Vec<_>>()
            }),
        )
        .with_width_from_item(Some(self.widest))
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .track_scroll(&self.scroll)
        .size_full();
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .h(px(40.))
                    .px_3()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(change.path.clone()),
                    )
                    .children(self.render_file_choice(change, cx))
                    .when(supported && self.proposal.is_none(), |d| {
                        d.child(
                            Button::new("review-refuse-file")
                                .label("Refuser le fichier")
                                .small()
                                .ghost()
                                .disabled(self.working)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(pick) = this.pick(None) {
                                        this.refuse(pick, cx);
                                    }
                                })),
                        )
                        .child(
                            Button::new("review-take-file")
                                .label("Reprendre le fichier")
                                .small()
                                .outline()
                                .disabled(self.working)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(pick) = this.pick(None) {
                                        cx.emit(ReviewEvent::Take(pick));
                                    }
                                })),
                        )
                    }),
            )
            .children(self.render_clash(change, cx))
            .children(change.becomes_executable().then(|| {
                div()
                    .px_3()
                    .pb_2()
                    .text_sm()
                    .text_color(cx.theme().warning)
                    .child("L'agent a rendu ce fichier exécutable.")
            }))
            .children(note.map(|note| {
                div()
                    .px_3()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(note)
            }))
            .child(div().flex_1().min_h_0().child(list))
            .children(self.render_draft(cx))
    }
}

impl Render for ReviewView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match (self.current().cloned(), &self.changes) {
            (Some(change), _) => h_flex()
                .flex_1()
                .min_h_0()
                .items_start()
                .child(self.render_files(cx))
                .child(self.render_change(&change, cx))
                .children(self.render_proposal(cx))
                .into_any_element(),
            (None, Some(_)) if self.proposal.is_some() => h_flex()
                .flex_1()
                .min_h_0()
                .items_start()
                .justify_center()
                .children(self.render_proposal(cx))
                .into_any_element(),
            // Des remarques restent à envoyer, même quand tous les blocs sont tranchés.
            (None, Some(_)) if !self.remarks.is_empty() => self.render_files(cx).into_any_element(),
            (None, Some(_)) => empty_state(
                "check",
                "Tout est relu",
                if self.pull.is_some() {
                    "Ce que vous avez envoyé est dans la pull request. Ce que vous avez repris est dans vos fichiers, sans commit."
                } else {
                    "Ce que vous avez repris est dans vos fichiers, sans commit."
                },
                cx,
            )
            .into_any_element(),
            (None, None) => div().flex_1().into_any_element(),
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
    use super::{Record, ReviewEvent, ReviewView, Workcopy};
    use gpui_kit::{Entity, TestAppContext, VisualTestContext};
    use std::{cell::RefCell, fs, path::Path, rc::Rc};

    pub(super) fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}");
    }

    fn left(view: &Entity<ReviewView>, cx: &mut VisualTestContext) -> usize {
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(!view.working);
            view.changes.as_ref().unwrap().len()
        })
    }

    #[gpui_kit::test]
    fn a_review_takes_refuses_and_goes_back(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let dir = tempfile::tempdir().unwrap();
        let root = rsdev_core::platform::canonical(dir.path())
            .unwrap()
            .join("projet");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("a.txt"), "un\ndeux\ntrois\n").unwrap();
        git(&root, &["init", "-q"]);
        git(&root, &["add", "."]);
        git(&root, &["commit", "-qm", "un"]);
        let copy = Workcopy::create(&root, &dir.path().join("tache")).unwrap();
        fs::write(copy.dir.join("a.txt"), "UN\ndeux\nTROIS\n").unwrap();
        fs::write(copy.dir.join("b.txt"), "neuf\n").unwrap();

        let (view, cx) =
            cx.add_window_view(|_, cx| ReviewView::new(copy, &Record::new(&root, "Essai"), cx));
        let opened = Rc::new(RefCell::new(Vec::new()));
        let seen = opened.clone();
        let _events = cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event, _| match event {
                ReviewEvent::Changed => seen.borrow_mut().push("compte".to_owned()),
                ReviewEvent::Open(path) => seen.borrow_mut().push(path.clone()),
                _ => {}
            })
        });
        let read = |name: &str| fs::read_to_string(root.join(name)).unwrap_or_default();
        assert_eq!(left(&view, cx), 2);

        // Une remarque vide ne compte pas ; une vraie cite le bloc.
        view.update_in(cx, |view, window, cx| {
            view.remark(1, window, cx);
            view.add_remark(cx);
            assert!(view.remarks.is_empty() && view.draft.is_none());
            view.remark(1, window, cx);
            let field = view.draft.as_ref().unwrap().1.clone();
            field.update(cx, |field, cx| field.set_value("En minuscules", window, cx));
            view.add_remark(cx);
            let remark = &view.remarks[0];
            assert_eq!((remark.line, remark.code.as_str()), (3, "-trois\n+TROIS"));
        });
        view.update(cx, |view, cx| {
            let pick = view.pick(Some(vec![1])).unwrap();
            view.take(pick, cx);
        });
        assert_eq!(left(&view, cx), 2);
        assert_eq!(read("a.txt"), "un\ndeux\nTROIS\n");

        view.update(cx, |view, cx| {
            let all = view.everything();
            view.refuse(all, cx);
        });
        assert_eq!(left(&view, cx), 0);
        assert_eq!(read("b.txt"), "", "refusé : rien dans le projet");
        view.update(cx, |view, cx| view.undo(cx));
        assert_eq!(left(&view, cx), 2);

        // Le projet change la même ligne : rien n'est écrit, puis les deux versions sur demande.
        fs::write(root.join("a.txt"), "moi\ndeux\nTROIS\n").unwrap();
        view.update(cx, |view, cx| {
            let all = view.everything();
            view.take(all, cx);
        });
        assert_eq!(left(&view, cx), 1);
        assert_eq!(
            (read("a.txt").as_str(), read("b.txt").as_str()),
            ("moi\ndeux\nTROIS\n", "neuf\n")
        );
        opened.borrow_mut().clear();
        view.update(cx, |view, cx| {
            let pick = view.clashes[0].pick.clone();
            view.take(pick, cx);
        });
        assert_eq!(left(&view, cx), 0);
        assert!(read("a.txt").starts_with("<<<<<<<"));
        assert_eq!(
            *opened.borrow(),
            ["compte", "a.txt"],
            "le compte avant d'ouvrir"
        );
    }
}
