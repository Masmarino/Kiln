//! Les fichiers changés et leurs lignes, tels que les montrent la relecture d'une tâche et celle d'une pull request.

use gpui_kit::component::{ActiveTheme as _, Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rsdev_core::atelier::relecture::{Change, Kind, Mark, Shown};

use crate::{
    appearance::{MONO, file_badge},
    widgets::lit,
};

pub const ROW: f32 = 24.;

/// Une ligne de la liste.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Head(usize),
    Line(usize, usize),
}

/// Les lignes à montrer, et le rang de la plus longue.
pub fn rows(change: &Change) -> (Vec<Row>, usize) {
    let (mut rows, mut widest, mut longest) = (Vec::new(), 0, 0);
    for (block, content) in change.blocks.iter().enumerate() {
        rows.push(Row::Head(block));
        for (line, shown) in content.lines.iter().enumerate() {
            let length = shown.readable().chars().count();
            if length > longest {
                (longest, widest) = (length, rows.len());
            }
            rows.push(Row::Line(block, line));
        }
    }
    (rows, widest)
}

/// Un fichier de la liste, avec un signe devant ses comptes.
pub fn file(
    ix: usize,
    change: &Change,
    selected: bool,
    sign: Option<Icon>,
    cx: &App,
) -> Stateful<Div> {
    let (dir, name) = change.path.rsplit_once('/').unwrap_or(("", &change.path));
    let (added, removed) = change.counts();
    let state = match change.kind {
        Kind::New => "Nouveau",
        Kind::Deleted => "Supprimé",
        Kind::Unsupported => "Lien",
        Kind::Modified if change.from.is_some() => "Renommé",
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
        .when(selected, |d| d.bg(lit(cx)))
        .when(!selected, |d| d.hover(|d| d.bg(cx.theme().accent)))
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
        .children(sign)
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
}

/// Une ligne de code, avec son numéro et son signe.
pub fn line(line: &Shown, cx: &App) -> Div {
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
        .child(div().pr_4().child(line.readable()))
}
