//! La fenêtre « Docker » : les conteneurs, leur état, leur journal.

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rsdev_core::{
    docker::{self, Action, Container},
    task::Task as Command,
};

use crate::appearance::icon;

pub enum DockerEvent {
    /// Afficher le journal dans le panneau Exécution.
    Logs(Command),
}

#[derive(Default)]
pub struct Docker {
    containers: Vec<Container>,
    error: Option<SharedString>,
    /// Une commande est en cours : les boutons attendent.
    busy: bool,
    loading: Option<Task<()>>,
}

impl EventEmitter<DockerEvent> for Docker {}

impl Docker {
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let listed = cx.background_spawn(async { docker::list() });
        self.loading = Some(cx.spawn(async move |this, cx| {
            let listed = listed.await;
            this.update(cx, |this, cx| {
                this.loading = None;
                match listed {
                    Ok(containers) => {
                        this.containers = containers;
                        this.error = None;
                    }
                    Err(error) => {
                        this.containers.clear();
                        this.error = Some(error.into());
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn act(&mut self, id: String, action: Action, cx: &mut Context<Self>) {
        self.busy = true;
        let done = cx.background_spawn(async move { docker::act(&id, action) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match done {
                    Ok(()) => this.refresh(cx),
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn row(
        &self,
        ix: usize,
        container: &Container,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let button = |name: &'static str, icon_name: &str, tip: &'static str, action: Action| {
            let id = container.id.clone();
            Button::new((name, ix))
                .icon(icon(icon_name))
                .tooltip(tip)
                .ghost()
                .xsmall()
                .disabled(self.busy)
                .on_click(cx.listener(move |this, _, _, cx| this.act(id.clone(), action, cx)))
        };
        let actions = h_flex()
            .w(px(80.))
            .gap_1()
            .map(|row| match container.running {
                true => row
                    .child(button("stop", "square", "Arrêter", Action::Stop))
                    .child(button(
                        "restart",
                        "refresh-cw",
                        "Redémarrer",
                        Action::Restart,
                    )),
                false => row.child(button("start", "play", "Démarrer", Action::Start)),
            });
        let shown = container.clone();
        h_flex()
            .px_2()
            .py_0p5()
            .gap_3()
            .hover(|d| d.bg(cx.theme().accent))
            .child(
                div()
                    .size(px(8.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(match container.running {
                        true => cx.theme().success,
                        false => cx.theme().muted_foreground,
                    }),
            )
            .child(
                div()
                    .w(px(220.))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(container.name.clone()),
            )
            .child(div().w(px(220.)).truncate().child(container.image.clone()))
            .child(
                div()
                    .w(px(170.))
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(container.status.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(container.ports.clone()),
            )
            .child(
                Button::new(("logs", ix))
                    .label("Journal")
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(DockerEvent::Logs(docker::logs(&shown)));
                    })),
            )
            .child(actions)
    }
}

impl Render for Docker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let containers = self.containers.clone();
        let rows: Vec<_> = containers
            .iter()
            .enumerate()
            .map(|(ix, container)| self.row(ix, container, cx))
            .collect();
        let running = containers.iter().filter(|c| c.running).count();
        let summary = match (&self.loading, containers.len()) {
            (Some(_), 0) => "Lecture…".to_owned(),
            (_, total) => format!("{running} en marche sur {total}"),
        };
        v_flex()
            .size_full()
            .text_sm()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .px_2()
                    .py_1()
                    .gap_2()
                    .child(
                        Button::new("refresh-containers")
                            .label("Actualiser")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(summary),
                    ),
            )
            .children(
                self.error
                    .clone()
                    .map(|error| div().px_3().text_color(cx.theme().danger).child(error)),
            )
            .child(
                v_flex()
                    .id("containers")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
    }
}
