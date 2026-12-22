//! L'habillage de la fenêtre : barre de titre, barres d'outils, onglets et barre d'état.

use gpui_kit::component::{
    Selectable as _, menu::ContextMenuExt as _, text::TextView, tooltip::Tooltip,
};

use super::templates;
use super::*;
use crate::appearance::{file_badge, icon};
use crate::widgets::{chassis, gap_handle, island, keycap, stripe_button};

/// Le gestionnaire de fichiers porte un autre nom selon le système.
const REVEAL: &str = if cfg!(target_os = "macos") {
    "Afficher dans le Finder"
} else if cfg!(windows) {
    "Afficher dans l'Explorateur"
} else {
    "Afficher dans le gestionnaire de fichiers"
};

fn tool(id: &'static str, glyph: &str, tip: &'static str) -> Button {
    Button::new(id)
        .icon(icon(glyph))
        .ghost()
        .small()
        .tooltip(crate::appearance::keys(tip))
}

impl Workspace {
    /// Les éléments cliquables de la barre sont opaques (`occlude`) : sous Windows, toute la barre est une zone « déplacer la
    /// fenêtre » pour le système, qui prend les clics (et agrandit la fenêtre au double clic) sauf là où un élément la masque.
    fn render_title(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let project = self.render_project_chip(cx);
        let branch = (!self.git.branch.is_empty()).then(|| {
            h_flex()
                .id("branch-chip")
                .occlude()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_md()
                .text_sm()
                .hover(|d| d.bg(cx.theme().accent))
                .child(icon("git-branch").small())
                .child(self.git.branch.clone())
                .when(self.git.ahead > 0, |d| {
                    d.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().success)
                            .child(format!("↑{}", self.git.ahead)),
                    )
                })
                .when(self.git.behind > 0, |d| {
                    d.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().warning)
                            .child(format!("↓{}", self.git.behind)),
                    )
                })
                .child(icon("chevron-down").xsmall())
                .on_click(cx.listener(|this, _, window, cx| this.choose_branch(window, cx)))
        });
        // Ce que ▶ lancera, écrit devant lui ; un clic sur le nom en choisit une autre.
        let chosen = self
            .last_launch
            .clone()
            .or_else(|| self.last_task.as_ref().map(|task| task.label.clone()))
            .unwrap_or_else(|| "Lancer…".to_owned());
        let run = h_flex()
            .h(px(28.))
            .pl_1()
            .pr_0p5()
            .gap_0p5()
            .rounded(px(8.))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .child(
                h_flex()
                    .id("run-choice")
                    .h(px(22.))
                    .px_2()
                    .gap_1()
                    .max_w(px(180.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_sm()
                    .hover(|d| d.bg(cx.theme().accent))
                    .child(div().min_w_0().truncate().child(chosen))
                    .child(icon("chevron-down").xsmall())
                    .tooltip(|window, cx| {
                        Tooltip::new(crate::appearance::keys("Choisir la commande (⌃⌥R)"))
                            .build(window, cx)
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.choose_task(window, cx))),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(cx.theme().border))
            .child(
                tool("run", "play", "Lancer (⌘R)")
                    .text_color(cx.theme().success)
                    .on_click(cx.listener(|this, _, window, cx| this.run_last(window, cx))),
            )
            .child(
                tool("debug", "bug", "Déboguer (⇧⌘D)")
                    .text_color(cx.theme().success)
                    .on_click(cx.listener(|this, _, window, cx| this.start_debugging(window, cx))),
            );
        let right = h_flex()
            .occlude()
            .gap_1()
            .pr_2()
            .child(run)
            .child(
                tool("theme", "sun-moon", "Thème clair ou sombre")
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_theme(cx))),
            )
            .child(
                tool("settings", "settings", "Réglages (⌘,)")
                    .on_click(cx.listener(|this, _, window, cx| this.show_settings(window, cx))),
            );
        // Le champ de recherche au centre : le chemin le plus court vers toute action.
        let search = h_flex()
            .id("title-search")
            .occlude()
            .w(px(360.))
            .min_w_0()
            .h(px(28.))
            .px_3()
            .gap_2()
            .items_center()
            .rounded(px(8.))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .cursor_pointer()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .hover(|d| d.border_color(cx.theme().primary))
            .child(icon("search").small())
            .child(div().flex_1().child("Chercher partout"))
            .children(keycap(crate::appearance::keys("⇧⌘A"), cx))
            .on_click(cx.listener(|this, _, window, cx| this.open_commands(window, cx)));
        TitleBar::new().bg(gpui::transparent_black()).child(
            h_flex()
                .w_full()
                .gap_2()
                .child(
                    h_flex()
                        // Deux côtés de même largeur (flex_1, base nulle) : la recherche, entre eux, reste au centre de la barre,
                        // quelle que soit la largeur des menus à gauche et des boutons à droite.
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        // Sous Windows, les boutons de la fenêtre (3 × 35 px) sont hors de cette zone : la gauche prend leur largeur
                        // moins l'écart, pour que la recherche soit au milieu de la fenêtre, pas de la zone.
                        .when(cfg!(target_os = "windows"), |d| d.pr(px(3. * 35. - 8.)))
                        .gap_2()
                        // Neuf menus prennent toute la gauche : ils se déplient à la demande, et le projet et la branche
                        // restent lisibles le reste du temps.
                        .children(self.menu_bar.is_some().then(|| {
                            div().pl_2().occlude().child(
                                tool(
                                    "menus",
                                    if self.menus_shown { "x" } else { "menu" },
                                    "Menus",
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.menus_shown = !this.menus_shown;
                                        cx.notify();
                                    },
                                )),
                            )
                        }))
                        .children(
                            self.menu_bar
                                .clone()
                                .filter(|_| self.menus_shown)
                                .map(|menu| div().occlude().child(menu)),
                        )
                        .when(!self.menus_shown, |d| d.child(project).children(branch)),
                )
                .child(search)
                .child(h_flex().flex_1().justify_end().child(right)),
        )
    }

    /// Le projet affiché, dans la barre de titre : un clic ouvre un autre dossier.
    fn render_project_chip(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tab = ProjectTab::new(self.root.as_deref());
        let (name, initials) = match self.root {
            Some(_) => (tab.name.clone(), tab.initials()),
            None => ("Kiln".into(), "K".to_owned()),
        };
        h_flex()
            .id("project-chip")
            .occlude()
            .gap_2()
            .px_2()
            .py_0p5()
            .rounded_md()
            .hover(|d| d.bg(cx.theme().accent))
            .child(
                h_flex()
                    .size(px(20.))
                    .justify_center()
                    .rounded_md()
                    .bg(tab.color())
                    .text_color(white())
                    .text_size(px(10.))
                    .font_weight(FontWeight::BOLD)
                    .child(initials),
            )
            .child(
                div()
                    .max_w(px(220.))
                    .truncate()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            )
            .child(icon("chevron-down").xsmall())
            .on_click(cx.listener(|this, _, window, cx| this.open_folder(&OpenFolder, window, cx)))
    }

    /// Les onglets de projet, comme ceux de WebStorm sur macOS : une barre sous le titre, des
    /// onglets de même largeur, le nom au centre et la croix à gauche au survol.
    fn render_projects(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (tabs, active) = &self.projects;
        let (tabs, active) = (tabs.clone(), *active);
        if tabs.len() < 2 {
            return None;
        }
        let bar = h_flex()
            .flex_shrink_0()
            .w_full()
            .h(px(30.))
            .bg(cx.theme().title_bar)
            .border_b_1()
            .border_color(cx.theme().border)
            .children(tabs.into_iter().enumerate().map(|(ix, tab)| {
                let current = ix == active;
                let path = tab.path.clone();
                let close = Button::new(("close-project", ix))
                    .icon(IconName::Close)
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(WorkspaceEvent::Close(ix));
                    }));
                h_flex()
                    .id(("project", ix))
                    .group("project")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px_1()
                    .gap_1()
                    .border_r_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .when(current, |d| d.bg(cx.theme().accent))
                    .when(!current, |d| {
                        d.text_color(cx.theme().muted_foreground)
                            .hover(|d| d.bg(cx.theme().accent.opacity(0.5)))
                    })
                    .child(
                        div()
                            .w(px(22.))
                            .flex_shrink_0()
                            .invisible()
                            .group_hover("project", |d| d.visible())
                            .child(close),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .justify_center()
                            .child(div().truncate().child(tab.name)),
                    )
                    // Le pendant de la croix, pour que le nom reste au centre.
                    .child(div().w(px(22.)).flex_shrink_0())
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |_, _, _, cx| cx.emit(WorkspaceEvent::Close(ix))),
                    )
                    .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkspaceEvent::Activate(ix))))
            }))
            .child(
                div().flex_shrink_0().px_1().child(
                    tool("add-project", "plus", "Ouvrir un projet dans un onglet")
                        .on_click(cx.listener(|this, _, window, cx| this.add_project(window, cx))),
                ),
            );
        Some(bar)
    }

    /// Les boutons verticaux qui ouvrent les fenêtres d'outils, rangés par usage : lancer, livrer, vérifier.
    fn render_stripe(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self.panel;
        let problems = self.problem_count();
        let button = |id, glyph, tip, target: Panel, cx: &App| {
            stripe_button(id, glyph, tip, panel == Some(target), cx)
        };
        fn toggle(
            target: Panel,
            cx: &mut Context<Workspace>,
        ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static + use<> {
            let workspace = cx.weak_entity();
            move |_, _, cx| {
                workspace
                    .update(cx, |this, cx| this.toggle_panel(target, cx))
                    .ok();
            }
        }
        let rule = |cx: &App| div().my_1p5().mx(px(14.)).h(px(1.)).bg(cx.theme().border);
        v_flex()
            .id("stripe")
            .h_full()
            .w(px(44.))
            .flex_shrink_0()
            .justify_between()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .child(
                        stripe_button(
                            "stripe-project",
                            "folder",
                            "Projet (⌘1)",
                            self.sidebar && self.commit.is_none(),
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
                    )
                    .child(
                        stripe_button(
                            "stripe-commit",
                            "git-commit-horizontal",
                            "Commit (⌘K)",
                            self.commit.is_some(),
                            cx,
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_commit(window, cx)),
                        ),
                    )
                    .child(
                        stripe_button(
                            "stripe-search",
                            "text-search",
                            "Chercher dans le projet (⇧⌘F)",
                            false,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_palette(Mode::Text, window, cx)
                        })),
                    ),
            )
            .child(
                v_flex()
                    .child(
                        button(
                            "stripe-run",
                            "circle-play",
                            "Exécution (⌘J)",
                            Panel::Output,
                            cx,
                        )
                        .on_click(toggle(Panel::Output, cx)),
                    )
                    .child(
                        button("stripe-debug", "bug-play", "Débogueur", Panel::Debug, cx)
                            .on_click(toggle(Panel::Debug, cx)),
                    )
                    .child(
                        button(
                            "stripe-tests",
                            "flask-conical",
                            "Tests (⌃R les lance)",
                            Panel::Tests,
                            cx,
                        )
                        .on_click(toggle(Panel::Tests, cx)),
                    )
                    .child(
                        button(
                            "stripe-services",
                            "server",
                            "Services (⌘8)",
                            Panel::Services,
                            cx,
                        )
                        .on_click(toggle(Panel::Services, cx)),
                    )
                    .child(
                        button("stripe-atelier", "anvil", "Atelier", Panel::Atelier, cx)
                            .when(self.atelier.read(cx).waiting(), |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top(px(4.))
                                        .right(px(9.))
                                        .size(px(7.))
                                        .rounded_full()
                                        .bg(cx.theme().warning),
                                )
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.show_atelier(cx))),
                    )
                    .child(rule(cx))
                    .child(
                        button(
                            "stripe-repositories",
                            "git-fork",
                            "Dépôts (⌘9)",
                            Panel::Repositories,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.show_repositories(cx))),
                    )
                    .child(
                        button(
                            "stripe-github",
                            "git-pull-request",
                            "Pull requests et issues GitHub",
                            Panel::Github,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.show_github(cx))),
                    )
                    .child(
                        button("stripe-docker", "container", "Docker", Panel::Docker, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.show_docker(cx))),
                    )
                    .child(
                        button(
                            "stripe-kube",
                            "ship-wheel",
                            "Pods Kubernetes",
                            Panel::Kube,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.show_kube(cx))),
                    )
                    .child(rule(cx))
                    .child(
                        button(
                            "stripe-quality",
                            "wand-sparkles",
                            "Qualité",
                            Panel::Quality,
                            cx,
                        )
                        .on_click(toggle(Panel::Quality, cx)),
                    )
                    .child(
                        button(
                            "stripe-security",
                            "shield-check",
                            "Sécurité",
                            Panel::Security,
                            cx,
                        )
                        .on_click(toggle(Panel::Security, cx)),
                    )
                    .child(
                        button(
                            "stripe-problems",
                            "circle-alert",
                            "Problèmes (⌘6)",
                            Panel::Problems,
                            cx,
                        )
                        .when(problems > 0, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(4.))
                                    .right(px(9.))
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(cx.theme().danger),
                            )
                        })
                        .on_click(toggle(Panel::Problems, cx)),
                    )
                    .child(
                        button(
                            "stripe-terminal",
                            "square-terminal",
                            "Terminal (⌃`)",
                            Panel::Terminal,
                            cx,
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_terminal(window, cx)),
                        ),
                    ),
            )
    }

    fn render_header(title: impl Into<SharedString>, cx: &App) -> Div {
        let title: SharedString = title.into();
        let glyph = match title.as_ref() {
            "Projet" => "folder",
            "Exécution" => "play",
            "Tests" => "flask-conical",
            "Sécurité" => "shield-check",
            "Qualité" => "wand-sparkles",
            "Remplacer" => "replace",
            "Docker" => "container",
            "GitHub" => "git-pull-request",
            "Kubernetes" => "ship-wheel",
            "Atelier" => "anvil",
            "Dépôts" => "git-branch",
            "Services" => "server",
            "Terminal" => "terminal",
            "Problèmes" => "circle-alert",
            "Débogueur" => "bug",
            _ => "panel-bottom",
        };
        h_flex()
            .flex_shrink_0()
            .h(px(38.))
            .pl_3()
            .pr_2()
            .gap_2()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(icon(glyph).small().text_color(cx.theme().muted_foreground))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .child(title),
                    ),
            )
    }

    fn render_project(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let actions =
            h_flex()
                .gap_0p5()
                .child(
                    tool("new-file", "file-plus", "Nouveau fichier (⌘N)").on_click(
                        cx.listener(|this, _, window, cx| this.ask_path(Mode::NewFile, window, cx)),
                    ),
                )
                .child(
                    tool("locate", "locate-fixed", "Montrer le fichier ouvert").on_click(
                        cx.listener(|this, _, _, cx| {
                            let open = this
                                .tabs
                                .get(this.active)
                                .map(|tab| tab.document.path().to_path_buf());
                            if let Some(path) = open {
                                this.reveal_in_tree(&path, cx);
                            }
                        }),
                    ),
                )
                .child(tool("reload", "refresh-cw", "Relire le disque").on_click(
                    cx.listener(|this, _, window, cx| this.refresh_from_disk(window, cx)),
                ))
                .child(
                    tool("collapse", "chevrons-down-up", "Tout replier")
                        .on_click(cx.listener(|this, _, _, cx| this.collapse_all(cx))),
                );
        v_flex()
            .size_full()
            .child(Self::render_header("Projet", cx).child(actions))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_1p5()
                    .pb_1p5()
                    .child(self.render_tree(cx)),
            )
    }

    fn render_tree(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = cx.weak_entity();
        let git = self.git.clone();
        let stack = self.stack.clone();
        let current = self
            .tabs
            .get(self.active)
            .map(|tab| tab.document.path().to_path_buf());
        tree(&self.tree, move |ix, entry, _, _, cx| {
            let path = PathBuf::from(entry.item().id.to_string());
            let label = entry.item().label.clone();
            let glyph = match (entry.is_folder(), entry.is_expanded()) {
                // Même largeur qu'une pastille : les noms des dossiers et des fichiers s'alignent.
                (true, open) => h_flex()
                    .flex_shrink_0()
                    .w(px(20.))
                    .justify_center()
                    .child(if open {
                        icon("folder-open").text_color(cx.theme().primary)
                    } else {
                        icon("folder").text_color(cx.theme().muted_foreground)
                    })
                    .into_any_element(),
                _ => file_badge(&label, cx),
            };
            let chevron = entry.is_folder().then(|| {
                icon(if entry.is_expanded() {
                    "chevron-down"
                } else {
                    "chevron-right"
                })
                .xsmall()
                .text_color(cx.theme().muted_foreground)
            });
            let color = git.changes.get(&path).map(|change| match change {
                git::Change::Modified => cx.theme().blue,
                git::Change::New => cx.theme().success,
                git::Change::Conflict => cx.theme().danger,
            });
            let folder = entry.is_folder();
            // Un dossier qui est un module porte le nom de sa technologie.
            let tech = folder
                .then(|| stack.module_at(&path))
                .flatten()
                .and_then(|m| m.techs.iter().next())
                .map(|t| t.label());
            let (stack, menu_workspace) = (stack.clone(), workspace.clone());
            // Le dossier où « Nouveau » écrira : lui-même, ou celui du fichier.
            let menu_dir = if folder {
                path.clone()
            } else {
                path.parent()
                    .map_or_else(|| path.clone(), Path::to_path_buf)
            };
            let workspace = workspace.clone();
            let testable = !folder && rsdev_core::scaffold::testable(&path);
            let (menu_target, target) = (workspace.clone(), path.clone());
            ListItem::new(ix)
                .rounded_md()
                .when(current.as_deref() == Some(path.as_path()), |d| {
                    d.bg(crate::widgets::lit(cx))
                })
                .py_0()
                .px_0()
                .child(
                    h_flex()
                        .id(("row", ix))
                        .relative()
                        .w_full()
                        .h(px(26.))
                        .pl(px(6. + 16. * entry.depth() as f32))
                        .pr_2()
                        .gap_1p5()
                        .text_sm()
                        // Un filet par niveau : on suit de l'œil à quel dossier appartient une ligne.
                        .children((0..entry.depth()).map(|level| {
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(px(13. + 16. * level as f32))
                                .w(px(1.))
                                .bg(cx.theme().border)
                        }))
                        .child(div().w(px(14.)).children(chevron))
                        .child(glyph)
                        .child(
                            div()
                                .when_some(color, |d, color| d.text_color(color))
                                .child(label),
                        )
                        .children(tech.map(|tech| {
                            div()
                                .ml_auto()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(tech)
                        }))
                        .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                            menu_target
                                .update(cx, |this, _| this.target = Some(target.clone()))
                                .ok();
                        })
                        .context_menu(move |menu, window, cx| {
                            let (stack, workspace, dir) =
                                (stack.clone(), menu_workspace.clone(), menu_dir.clone());
                            menu.submenu("Nouveau", window, cx, move |menu, _, _| {
                                let menu = menu.menu("Fichier ou dossier…", Box::new(TreeNewFile));
                                templates::new_menu(menu, &stack, &dir, &workspace)
                            })
                            .when(testable, |menu| {
                                menu.menu("Créer le test", Box::new(TreeCreateTest))
                            })
                            .separator()
                            .menu("Renommer…", Box::new(TreeRename))
                            .separator()
                            .menu("Copier le chemin", Box::new(TreeCopyPath))
                            .menu(REVEAL, Box::new(TreeReveal))
                            .menu("Ignorer avec Git", Box::new(TreeIgnore))
                            .separator()
                            .menu("Mettre à la corbeille…", Box::new(TreeDelete))
                        }),
                )
                .on_click(move |_, window, cx| {
                    if !folder {
                        workspace
                            .update(cx, |this, cx| this.open_at(path.clone(), None, window, cx))
                            .ok();
                    }
                })
        })
        .size_full()
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = self.tabs.iter().enumerate().map(|(ix, tab)| {
            let name = tab.document.name();
            let path = tab.document.path().to_path_buf();
            let active = ix == self.active;
            let modified = tab.modified;
            let group = SharedString::from(format!("tab-{ix}"));
            h_flex()
                .id(("tab", ix))
                .group(group.clone())
                .flex_shrink_0()
                .h(px(28.))
                .pl_2()
                .pr_0p5()
                .gap_1p5()
                .items_center()
                .rounded(px(7.))
                .cursor_pointer()
                .text_sm()
                .when(active, |d| {
                    d.bg(cx.theme().list_active)
                        .text_color(cx.theme().foreground)
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!active, |d| {
                    d.text_color(cx.theme().muted_foreground).hover(|d| {
                        d.bg(cx.theme().list_hover)
                            .text_color(cx.theme().foreground)
                    })
                })
                .child(file_badge(&name, cx))
                .child(name)
                .child(
                    div()
                        .size(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            // Un point quand le fichier a changé, la croix au survol ou sur l'onglet actif.
                            Button::new(("close-tab", ix))
                                .icon(IconName::Close)
                                .ghost()
                                .xsmall()
                                .opacity(if active { 1. } else { 0. })
                                .group_hover(group, |d| d.opacity(1.))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.close(ix, window, cx);
                                })),
                        )
                        .when(modified, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(cx.theme().primary),
                            )
                        }),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.activate(ix, window, cx)))
                // Le clic droit choisit l'onglet sur lequel le menu agira.
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, window, cx| {
                        this.target = Some(path.clone());
                        this.activate(ix, window, cx);
                    }),
                )
        });
        let bar = h_flex()
            .id("tab-strip")
            .w_full()
            .h(px(40.))
            .px_1p5()
            .gap_1()
            .overflow_x_scroll()
            .children(tabs);
        div()
            .id("tab-bar")
            .flex_1()
            .min_w_0()
            .child(bar)
            .context_menu(|menu, _, _| {
                menu.menu("Fermer", Box::new(CloseTab))
                    .menu("Fermer les autres", Box::new(CloseOtherTabs))
                    .menu("Tout fermer", Box::new(CloseAllTabs))
                    .separator()
                    .menu("Rouvrir le dernier fermé", Box::new(ReopenTab))
                    .separator()
                    .menu("Copier le chemin", Box::new(TreeCopyPath))
                    .menu(REVEAL, Box::new(TreeReveal))
            })
    }

    /// Le chemin du fichier actif, dans la barre d'état tant qu'aucun message ne l'occupe.
    fn render_breadcrumbs(&self, path: &Path, cx: &App) -> impl IntoElement {
        let shown = self
            .root
            .as_ref()
            .and_then(|r| path.strip_prefix(r).ok())
            .unwrap_or(path);
        let parts: Vec<String> = shown
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let last = parts.len().saturating_sub(1);
        h_flex()
            .min_w_0()
            .overflow_hidden()
            .gap_1()
            .children(parts.into_iter().enumerate().flat_map(|(ix, part)| {
                let separator = (ix > 0).then(|| icon("chevron-right").xsmall().into_any_element());
                let shown = div().when(ix == last, |d| d.text_color(cx.theme().foreground));
                separator
                    .into_iter()
                    .chain([shown.child(part).into_any_element()])
            }))
            .children(self.symbols_here(path, cx).into_iter().flat_map(|name| {
                [
                    icon("chevron-right").xsmall().into_any_element(),
                    div()
                        .text_color(cx.theme().foreground)
                        .child(name)
                        .into_any_element(),
                ]
            }))
    }

    /// Une action de l'écran d'accueil : elle se lance au clic, son raccourci est rappelé à droite.
    fn welcome_action<A: Action + Clone>(
        &self,
        id: &'static str,
        glyph: &'static str,
        label: &'static str,
        keys: &'static str,
        action: A,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        h_flex()
            .id(id)
            .h(px(34.))
            .px_3()
            .gap_3()
            .items_center()
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|d| d.bg(cx.theme().list_active))
            .child(icon(glyph).text_color(cx.theme().primary))
            .child(div().flex_1().child(label))
            .children(keycap(crate::appearance::keys(keys), cx))
            .on_click(cx.listener(move |_, _, window, cx| {
                window.dispatch_action(Box::new(action.clone()), cx)
            }))
            .into_any_element()
    }

    /// L'écran sans fichier ouvert : où l'on est, ce qu'on peut faire, et de quoi reprendre.
    fn render_welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let row = |id: (&'static str, usize),
                   glyph: AnyElement,
                   name: String,
                   detail: String,
                   cx: &App| {
            h_flex()
                .id(id)
                .h(px(32.))
                .px_3()
                .gap_3()
                .items_center()
                .rounded(px(8.))
                .cursor_pointer()
                .hover(|d| d.bg(cx.theme().list_active))
                .child(glyph)
                .child(div().flex_shrink_0().child(name))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(detail),
                )
        };
        let name_of = |path: &Path| {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let recent: Vec<AnyElement> = match self.root.as_deref() {
            None => self
                .state
                .recent
                .iter()
                .filter(|p| p.is_dir())
                .take(7)
                .enumerate()
                .map(|(ix, path)| {
                    let path = path.clone();
                    let glyph = icon("folder").text_color(cx.theme().muted_foreground);
                    let detail = path.display().to_string();
                    row(
                        ("recent", ix),
                        glyph.into_any_element(),
                        name_of(&path),
                        detail,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.set_root(path.clone(), cx)))
                    .into_any_element()
                })
                .collect(),
            Some(root) => self
                .recent_files
                .iter()
                .filter(|p| p.is_file())
                .take(7)
                .enumerate()
                .map(|(ix, path)| {
                    let path = path.clone();
                    let name = name_of(&path);
                    let detail = path
                        .strip_prefix(root)
                        .unwrap_or(&path)
                        .parent()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    row(("recent-file", ix), file_badge(&name, cx), name, detail, cx)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_at(path.clone(), None, window, cx)
                        }))
                        .into_any_element()
                })
                .collect(),
        };
        let actions: Vec<AnyElement> = if self.root.is_none() {
            vec![
                self.welcome_action(
                    "w-open",
                    "folder-open",
                    "Ouvrir un dossier",
                    "⌘O",
                    OpenFolder,
                    cx,
                ),
                self.welcome_action("w-clone", "git-branch", "Cloner un dépôt", "", GitClone, cx),
                self.welcome_action(
                    "w-ssh",
                    "server",
                    "Ouvrir un dossier distant",
                    "",
                    SshOpenFolder,
                    cx,
                ),
            ]
        } else {
            vec![
                self.welcome_action(
                    "w-search",
                    "search",
                    "Chercher partout",
                    "⇧⌘A",
                    SearchEverywhere,
                    cx,
                ),
                self.welcome_action(
                    "w-file",
                    "file-search",
                    "Aller au fichier",
                    "⌘P",
                    FindFile,
                    cx,
                ),
                self.welcome_action(
                    "w-text",
                    "text-search",
                    "Chercher dans le projet",
                    "⇧⌘F",
                    FindText,
                    cx,
                ),
                self.welcome_action("w-run", "play", "Lancer", "⌘R", RunFirst, cx),
                self.welcome_action("w-debug", "bug", "Déboguer", "⇧⌘D", StartDebug, cx),
            ]
        };
        let changed = self.git.changes.keys().filter(|p| p.is_file()).count();
        let (title, subtitle) = match self.root.as_deref() {
            None => (
                "Kiln".to_owned(),
                "Un IDE écrit en Rust, by SkollN".to_owned(),
            ),
            Some(root) if self.git.branch.is_empty() => {
                (name_of(root), "Sans dépôt Git".to_owned())
            }
            Some(root) => (
                name_of(root),
                match changed {
                    0 => format!("Sur {}, rien à valider", self.git.branch),
                    1 => format!("Sur {}, 1 fichier modifié", self.git.branch),
                    n => format!("Sur {}, {n} fichiers modifiés", self.git.branch),
                },
            ),
        };
        let heading = |text: &'static str, cx: &App| {
            div()
                .pt_6()
                .pb_1()
                .px_3()
                .text_color(cx.theme().muted_foreground)
                .child(text)
        };
        let glow = cx
            .theme()
            .primary
            .opacity(if cx.theme().is_dark() { 0.35 } else { 0.25 });
        let logo = div()
            .size(px(68.))
            .flex_shrink_0()
            .rounded(px(16.))
            .shadow(vec![BoxShadow {
                color: glow,
                offset: point(px(0.), px(0.)),
                blur_radius: px(48.),
                spread_radius: px(2.),
                inset: false,
            }])
            .child(img(crate::appearance::logo()).size_full());
        let title = v_flex()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .truncate()
                    .text_size(px(28.))
                    .line_height(px(34.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(subtitle),
            );
        div()
            .id("welcome")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(520.))
                    .px_4()
                    .pt(px(88.))
                    .pb_8()
                    .text_sm()
                    .child(
                        h_flex()
                            .px_3()
                            .pb_8()
                            .gap_5()
                            .items_center()
                            .child(logo)
                            .child(title),
                    )
                    .children(actions)
                    .when(!recent.is_empty(), |d| {
                        d.child(heading(
                            if self.root.is_none() {
                                "Projets récents"
                            } else {
                                "Fichiers récents"
                            },
                            cx,
                        ))
                        .children(recent)
                    }),
            )
    }

    fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tabs.get(self.active);
        let position = tab.map(|tab| {
            let at = tab.editor.read(cx).cursor_position();
            format!("{}:{}", at.line + 1, at.character + 1)
        });
        let language =
            tab.map(|tab| crate::appearance::language_label(language_for(tab.document.path())));
        let (errors, warnings) = self.diagnostic_counts();
        let pill = |id: &'static str, cx: &App| {
            h_flex()
                .id(id)
                .h(px(20.))
                .px_2()
                .gap_1()
                .items_center()
                .rounded_md()
                .cursor_pointer()
                .hover(|d| d.bg(cx.theme().accent))
        };
        let count = |glyph: &'static str, n: usize, color: Hsla, cx: &App| {
            h_flex()
                .gap_1()
                .items_center()
                .text_color(if n > 0 {
                    color
                } else {
                    cx.theme().muted_foreground
                })
                .child(icon(glyph).xsmall())
                .child(n.to_string())
        };
        let problems = match self.server_activity() {
            Some(activity) => pill("problem-count", cx).child(activity),
            None if self.servers.is_empty() && self.lint.is_empty() => {
                pill("problem-count", cx).child(count("circle-check", 0, cx.theme().success, cx))
            }
            None => pill("problem-count", cx)
                .child(count("circle-x", errors, cx.theme().danger, cx))
                .child(count("triangle-alert", warnings, cx.theme().warning, cx)),
        }
        .tooltip(|window, cx| {
            Tooltip::new(crate::appearance::keys("Problèmes (⌘6)")).build(window, cx)
        })
        .on_click(cx.listener(|this, _, _, cx| this.toggle_panel(Panel::Problems, cx)));
        h_flex()
            .flex_shrink_0()
            .h(px(28.))
            .justify_between()
            .px_2()
            .gap_4()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(match tab.filter(|_| self.status.is_empty()) {
                Some(tab) => div()
                    .min_w_0()
                    .px_1()
                    .child(self.render_breadcrumbs(tab.document.path(), cx)),
                None => div().min_w_0().px_1().truncate().child(self.status.clone()),
            })
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1()
                    .child(problems)
                    .children(self.line_blame(cx).map(|blame| {
                        div()
                            .max_w(px(420.))
                            .px_2()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(blame)
                    }))
                    .children(position.map(|p| {
                        pill("position", cx)
                            .child(p)
                            .tooltip(|window, cx| {
                                Tooltip::new(crate::appearance::keys("Aller à la ligne (⌘L)"))
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, window, cx| this.ask_line(window, cx)))
                    }))
                    .children(self.ready_update.as_ref().map(|package| {
                        pill("ready-update", cx)
                            .text_color(cx.theme().primary)
                            .child(format!("Kiln {} prêt — installer", package.version))
                            .tooltip(|window, cx| {
                                Tooltip::new("Redémarrer Kiln sur la nouvelle version")
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.install_update(cx)))
                    }))
                    .children((self.usage.own_bytes > 0).then(|| {
                        let usage = self.usage;
                        let size = rsdev_core::system::size_label;
                        let total = size(usage.own_bytes + usage.children_bytes);
                        let detail = format!(
                            "Kiln {} ; serveurs, terminaux et tâches {} ; processeur {:.0} % d'un cœur",
                            size(usage.own_bytes),
                            size(usage.children_bytes),
                            usage.cpu
                        );
                        pill("usage", cx)
                            .child(format!("{total} · {:.0} %", usage.cpu))
                            .tooltip(move |window, cx| {
                                Tooltip::new(detail.clone()).build(window, cx)
                            })
                    }))
                    .children(self.stack_label().map(|label| {
                        pill("stack", cx)
                            .child(icon("layers").xsmall())
                            .child(label)
                            .tooltip(|window, cx| {
                                Tooltip::new("Technologies et modules du projet").build(window, cx)
                            })
                            .on_click(
                                cx.listener(|this, _, window, cx| this.show_stack(window, cx)),
                            )
                    }))
                    // « Rust » pour le projet et « Rust » pour le fichier : une fois suffit.
                    .children(language.filter(|l| self.stack_label().as_deref() != Some(l.as_ref())).map(|l| {
                        pill("language", cx).child(l).tooltip(|window, cx| {
                            Tooltip::new("Langage du fichier").build(window, cx)
                        })
                    }))
                    .when(tab.is_some(), |d| {
                        d.child(pill("encoding", cx).child("UTF-8"))
                    }),
            )
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = match self.tabs.get(self.active) {
            Some(tab) => {
                let path = tab.document.path().to_path_buf();
                let editor = tab.editor.clone();
                let markdown = language_for(&path) == "markdown";
                // Un clic sur les numéros de ligne ou la colonne des pastilles pose ou retire un point d'arrêt.
                let gutter = editor.clone();
                let annotation = tab.annotation.clone();
                let code = div()
                    .size_full()
                    .relative()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            let hit = gutter.read(cx).hit_test(event.position);
                            if let Some(hit) = hit
                                && let gpui_kit::component::input::InputHitArea::Gutter {
                                    column:
                                        Some(
                                            gpui_kit::component::input::GutterColumn::Icons
                                            | gpui_kit::component::input::GutterColumn::LineNumbers,
                                        ),
                                    ..
                                } = hit.area
                                && let Some(row) = hit.row
                            {
                                this.toggle_breakpoint_at(row as u32, cx);
                            }
                        }),
                    )
                    // En rangée inversée : l'éditeur est mis en page avant la colonne d'annotation, qui lit ainsi sa
                    // disposition du moment, mais la colonne s'affiche à sa gauche.
                    .child(
                        div()
                            .flex()
                            .flex_row_reverse()
                            .size_full()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .child(Editor::new(&editor).h_full().bordered(false)),
                            )
                            .children(self.annotate.then(|| {
                                self.render_annotation_column(editor.clone(), annotation, cx)
                            })),
                    )
                    .children(self.render_blame_popup(cx));
                let body = if markdown && self.preview {
                    let text = editor.read(cx).value();
                    let preview = TextView::markdown("preview", text)
                        .selectable(true)
                        .scrollable(true);
                    h_resizable("editor-and-preview")
                        .child(resizable_panel().child(code))
                        .child(resizable_panel().child(div().size_full().p_4().child(preview)))
                        .into_any_element()
                } else {
                    self.render_panes(code.into_any_element())
                };
                let send = path
                    .extension()
                    .is_some_and(|e| e == "http" || e == "rest")
                    .then(|| {
                        tool("send-request", "send", "Envoyer la requête (⌥⌘↩)")
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| this.send_request(cx)))
                    });
                let toggle = markdown.then(|| {
                    tool("preview", "eye", "Aperçu (⇧⌘M)")
                        .xsmall()
                        .selected(self.preview)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_preview(cx)))
                });
                v_flex()
                    .size_full()
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .pr_2()
                            .gap_1()
                            .child(self.render_tabs(cx))
                            .children(send)
                            .children(toggle),
                    )
                    .children(self.render_conflict_bar(cx))
                    .child(div().flex_1().min_h_0().child(body))
                    .children(self.render_signature(cx))
                    .into_any_element()
            }
            None => self.render_welcome(cx).into_any_element(),
        };
        // Les réglages, une image ou une base prennent la place de l'éditeur ; le panneau du bas reste utilisable.
        let editor = self.render_viewer(cx).unwrap_or(editor);

        let panel: Option<(&str, AnyElement)> = match self.panel {
            Some(Panel::Output) => Some(("Exécution", self.runner.clone().into_any_element())),
            Some(Panel::Tests) => Some(("Tests", self.tests.clone().into_any_element())),
            Some(Panel::Security) => Some(("Sécurité", self.security.clone().into_any_element())),
            Some(Panel::Quality) => Some(("Qualité", self.quality_view.clone().into_any_element())),
            Some(Panel::Replace) => Some(("Remplacer", self.replace.clone().into_any_element())),
            Some(Panel::Docker) => Some(("Docker", self.docker.clone().into_any_element())),
            Some(Panel::Github) => Some(("GitHub", self.github.clone().into_any_element())),
            Some(Panel::Kube) => Some(("Kubernetes", self.kube.clone().into_any_element())),
            Some(Panel::Atelier) => Some(("Atelier", self.atelier.clone().into_any_element())),
            Some(Panel::Repositories) => {
                Some(("Dépôts", self.repositories.clone().into_any_element()))
            }
            Some(Panel::Services) => Some(("Services", self.services.clone().into_any_element())),
            Some(Panel::Terminal) => self.render_terminals(cx).map(|t| ("Terminal", t)),
            Some(Panel::Problems) => Some(("Problèmes", self.render_problems(cx))),
            Some(Panel::Debug) => Some(("Débogueur", self.render_debugger(cx))),
            None => None,
        };
        let main = match panel {
            Some((title, panel)) => {
                let hide = tool("hide-panel", "minus", "Masquer").on_click(cx.listener(
                    |this, _, window, cx| {
                        this.panel = None;
                        this.focus_editor(window, cx);
                    },
                ));
                let panel = v_flex()
                    .size_full()
                    .child(Self::render_header(title, cx).child(hide))
                    .child(div().flex_1().min_h_0().child(panel));
                let editor = island(cx.theme().background, cx).child(editor);
                let panel = island(cx.theme().sidebar, cx).child(panel);
                v_resizable("editor-and-panel")
                    .with_handle_appearance(gap_handle())
                    .child(resizable_panel().child(div().size_full().pb(px(3.)).child(editor)))
                    .child(
                        resizable_panel()
                            .size(px(320.))
                            .child(div().size_full().pt(px(3.)).child(panel)),
                    )
                    .into_any_element()
            }
            None => island(cx.theme().background, cx)
                .child(editor)
                .into_any_element(),
        };
        let main = match (&self.conflicts, &self.commit) {
            _ if let Some((view, _)) = &self.review => island(cx.theme().background, cx)
                .child(view.clone())
                .into_any_element(),
            (Some((view, _)), _) => island(cx.theme().background, cx)
                .child(view.clone())
                .into_any_element(),
            (None, Some((view, _))) => view.clone().into_any_element(),
            (None, None) => main,
        };
        let body = if self.sidebar
            && !self.zen
            && self.root.is_some()
            && self.commit.is_none()
            && self.conflicts.is_none()
            && self.review.is_none()
        {
            let project = island(cx.theme().sidebar, cx).child(self.render_project(cx));
            h_resizable("main")
                .with_handle_appearance(gap_handle())
                .child(
                    resizable_panel()
                        .size(px(280.))
                        .child(div().size_full().pr(px(3.)).child(project)),
                )
                .child(resizable_panel().child(div().size_full().pl(px(3.)).child(main)))
                .into_any_element()
        } else {
            main
        };

        let root = v_flex()
            .size_full()
            // Le châssis : la lumière vient du haut, et chaque zone de travail y est un îlot.
            .bg(chassis(cx))
            .text_color(cx.theme().foreground)
            .key_context(CONTEXT)
            // Le Tab de l'éditeur (indenter) est plus profond que ce contexte : on l'intercepte à l'aller, et seulement
            // pendant la visite des arrêts d'un extrait. Échap y met fin sans empêcher l'éditeur de le traiter.
            .capture_action(cx.listener(
                |this, _: &gpui_kit::component::input::IndentInline, window, cx| {
                    if this.snippet_session.is_some() {
                        cx.stop_propagation();
                        this.snippet_next(window, cx);
                    }
                },
            ))
            .capture_action(cx.listener(
                |this, _: &gpui_kit::component::input::Escape, window, cx| {
                    if this.snippet_session.is_some() {
                        this.snippet_end(window, cx);
                    }
                },
            ))
            .track_focus(&self.focus)
            .relative()
            .child(self.render_title(cx))
            .children(self.render_projects(cx).filter(|_| !self.zen))
            .children(self.render_trust_bar(cx))
            .children(self.render_operation_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .pr(px(8.))
                    .pb(px(2.))
                    .when(self.menus_shown, |d| {
                        d.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.menus_shown = false;
                                cx.notify();
                            }),
                        )
                    })
                    .when(self.zen, |d| d.pl(px(8.)))
                    .when(!self.zen, |d| d.child(self.render_stripe(cx)))
                    .child(div().flex_1().min_w_0().h_full().child(body)),
            )
            .when(!self.zen, |d| d.child(self.render_status(cx)))
            .children(self.palette.as_ref().map(|(palette, _)| {
                h_flex()
                    .absolute()
                    .top(px(60.))
                    .left_0()
                    .right_0()
                    .justify_center()
                    .child(palette.clone())
            }))
            .children(self.render_tools(cx));
        self.register_actions(root, cx)
    }
}
