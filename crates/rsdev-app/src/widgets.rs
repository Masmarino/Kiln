//! Les petits composants que plusieurs vues partagent, pour que l'interface reste cohérente.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// Un onglet de section (Failles, Changements…) : texte seul, souligné en orange quand il est choisi.
pub fn section_tab(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    cx: &App,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(32.))
        .px_3()
        .cursor_pointer()
        .text_sm()
        .border_b_2()
        .border_color(if selected {
            cx.theme().primary
        } else {
            gpui::transparent_black()
        })
        .text_color(if selected {
            cx.theme().foreground
        } else {
            cx.theme().muted_foreground
        })
        .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD))
        .when(!selected, |d| {
            d.hover(|d| d.text_color(cx.theme().foreground))
        })
        .child(label.into())
}
