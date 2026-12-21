//! Les petits composants que plusieurs vues partagent, pour que l'interface reste cohérente.

use gpui_kit::component::{ActiveTheme as _, v_flex};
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

/// Le châssis de la fenêtre : la lumière du logo tombe du haut et s'éteint vers le bas.
pub fn chassis(cx: &App) -> Background {
    let top: Hsla = if cx.theme().is_dark() {
        rgb(0x12384C).into()
    } else {
        rgb(0xBFE3EF).into()
    };
    linear_gradient(
        180.,
        linear_color_stop(top, 0.),
        linear_color_stop(cx.theme().title_bar, 0.42),
    )
}

/// Un îlot : une surface arrondie posée sur le châssis. GPUI coupe ce qui dépasse au carré, pas selon l'arrondi : la marge du
/// bas tient les fonds du contenu (éditeur, terminal, lignes choisies) hors des coins.
pub fn island(background: Hsla, cx: &App) -> Div {
    div()
        .size_full()
        .overflow_hidden()
        .pb(px(8.))
        .rounded(px(12.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(background)
}

/// La poignée entre deux îlots : rien au repos, l'espace suffit ; un trait de lumière au survol.
pub fn gap_handle() -> gpui_kit::base::ResizeHandleRenderer {
    use gpui_kit::base::ResizeHandleState as State;
    std::rc::Rc::new(|handle, _, cx| {
        let (length, opacity) = match handle.state() {
            State::Idle => return Some(div().size(px(1.)).into_any_element()),
            State::Hovered => (px(36.), 0.6),
            State::Pressed | State::Dragging => (px(64.), 1.),
        };
        let pill = div()
            .flex_none()
            .rounded_full()
            .bg(cx.theme().primary.opacity(opacity));
        let line = div().flex_none().flex();
        Some(match handle.axis() {
            Axis::Horizontal => line
                .w(px(1.))
                .h_full()
                .items_center()
                .child(pill.w(px(3.)).h(length).ml(px(-1.)))
                .into_any_element(),
            _ => line
                .h(px(1.))
                .w_full()
                .justify_center()
                .child(pill.h(px(3.)).w(length).mt(px(-1.)))
                .into_any_element(),
        })
    })
}

/// Le fond de ce qui est choisi : la lumière de l'accent, que la bibliothèque voile à 20 %.
pub fn lit(cx: &App) -> Hsla {
    cx.theme().list_active
}

/// Un raccourci clavier, dans une touche discrète. Rien si le texte est vide.
pub fn keycap(keys: impl Into<SharedString>, cx: &App) -> Option<Div> {
    let keys: SharedString = keys.into();
    (!keys.is_empty()).then(|| {
        div()
            .flex_shrink_0()
            .px_1p5()
            .rounded(px(4.))
            .border_1()
            .border_color(cx.theme().border)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(keys)
    })
}

/// Un bouton de la bande de gauche. Choisi, il s'éclaire et porte un trait de lumière du côté de la fenêtre.
pub fn stripe_button(
    id: &'static str,
    glyph: &'static str,
    tip: &'static str,
    selected: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(crate::appearance::keys(tip))
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .w(px(44.))
        .h(px(30.))
        .cursor_pointer()
        .text_color(if selected {
            theme.primary
        } else {
            theme.muted_foreground
        })
        .when(!selected, |d| d.hover(|d| d.text_color(theme.foreground)))
        .when(selected, |d| {
            d.child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(6.))
                    .w(px(3.))
                    .h(px(18.))
                    .rounded_r(px(3.))
                    .bg(theme.primary),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(30.))
                .rounded(px(7.))
                .when(selected, |d| d.bg(lit(cx)))
                .child(crate::appearance::icon(glyph).size(px(17.))),
        )
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(crate::appearance::keys(tip))
                .build(window, cx)
        })
}

/// L'état vide d'une liste : une icône, ce qui se passe et, dessous, ce qu'on peut faire.
pub fn empty_state(
    glyph: &'static str,
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    cx: &App,
) -> Div {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .p_4()
        .child(
            div()
                .size(px(40.))
                .rounded(px(12.))
                .flex()
                .items_center()
                .justify_center()
                .bg(lit(cx))
                .child(crate::appearance::icon(glyph).text_color(cx.theme().primary)),
        )
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.theme().foreground)
                .child(title.into()),
        )
        .child(
            div()
                .max_w(px(520.))
                .text_xs()
                .text_center()
                .text_color(cx.theme().muted_foreground)
                .child(hint.into()),
        )
}
