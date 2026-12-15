//! L'habillage de la fenêtre : barre de titre, barres d'outils, onglets et barre d'état.

use gpui_kit::component::{
    Selectable as _, menu::ContextMenuExt as _, text::TextView, tooltip::Tooltip,
};

use super::*;
use crate::appearance::{file_icon, icon};

fn tool(id: &'static str, glyph: &str, tip: &'static str) -> Button {
    Button::new(id)
        .icon(icon(glyph))
        .ghost()
        .small()
        .tooltip(tip)
}

impl Workspace {
    fn render_title(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let project = self.render_project_chip(cx);
        let branch = (!self.git.branch.is_empty()).then(|| {
            h_flex()
                .id("branch-chip")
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
        let right = h_flex()
            .gap_1()
            .pr_2()
            .child(
                tool("run", "play", "Lancer (⌘R)")
                    .text_color(cx.theme().success)
                    .on_click(cx.listener(|this, _, _, cx| this.run_named(None, cx))),
            )
            .child(
                tool("debug", "bug", "Déboguer (⇧⌘D)")
                    .text_color(cx.theme().success)
                    .on_click(cx.listener(|this, _, window, cx| this.start_debugging(window, cx))),
            )
            .child(
                tool("search", "search", "Chercher partout (⇧⌘A)")
                    .on_click(cx.listener(|this, _, window, cx| this.open_commands(window, cx))),
            )
            .child(
                tool("theme", "sun-moon", "Thème clair ou sombre")
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_theme(cx))),
            );
        TitleBar::new().child(
            h_flex()
                .w_full()
                .justify_between()
                .child(h_flex().min_w_0().gap_2().child(project).children(branch))
                .child(right),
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

    /// Les boutons verticaux qui ouvrent les fenêtres d'outils.
    fn render_stripe(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self.panel;
        let problems = self.problem_count();
        v_flex()
            .h_full()
            .w(px(40.))
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .py_2()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        tool("stripe-project", "folder", "Projet (⌘1)")
                            .selected(self.sidebar && self.commit.is_none())
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
                    )
                    .child(
                        tool("stripe-commit", "git-commit-horizontal", "Commit (⌘K)")
                            .selected(self.commit.is_some())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.toggle_commit(window, cx)),
                            ),
                    )
                    .child(
                        tool(
                            "stripe-search",
                            "text-search",
                            "Chercher dans le projet (⇧⌘F)",
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_palette(Mode::Text, window, cx)
                        })),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        tool("stripe-run", "circle-play", "Exécution (⌘J)")
                            .selected(panel == Some(Panel::Output))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.toggle_panel(Panel::Output, cx)),
                            ),
                    )
                    .child(
                        tool("stripe-repositories", "git-fork", "Dépôts (⌘9)")
                            .selected(panel == Some(Panel::Repositories))
                            .on_click(cx.listener(|this, _, _, cx| this.show_repositories(cx))),
                    )
                    .child(
                        tool("stripe-docker", "container", "Docker")
                            .selected(panel == Some(Panel::Docker))
                            .on_click(cx.listener(|this, _, _, cx| this.show_docker(cx))),
                    )
                    .child(
                        tool("stripe-services", "server", "Services (⌘8)")
                            .selected(panel == Some(Panel::Services))
                            .on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_panel(Panel::Services, cx)
                                }),
                            ),
                    )
                    .child(
                        tool("stripe-tests", "flask-conical", "Tests (⌃R les lance)")
                            .selected(panel == Some(Panel::Tests))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.toggle_panel(Panel::Tests, cx)),
                            ),
                    )
                    .child(
                        tool("stripe-quality", "wand-sparkles", "Qualité")
                            .selected(panel == Some(Panel::Quality))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.toggle_panel(Panel::Quality, cx)),
                            ),
                    )
                    .child(
                        tool("stripe-security", "shield-lock", "Sécurité")
                            .selected(panel == Some(Panel::Security))
                            .on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_panel(Panel::Security, cx)
                                }),
                            ),
                    )
                    .child(
                        tool("stripe-debug", "bug-play", "Débogueur")
                            .selected(panel == Some(Panel::Debug))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.toggle_panel(Panel::Debug, cx)),
                            ),
                    )
                    .child(
                        div()
                            .relative()
                            .child(
                                tool("stripe-problems", "circle-alert", "Problèmes (⌘6)")
                                    .selected(panel == Some(Panel::Problems))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_panel(Panel::Problems, cx)
                                    })),
                            )
                            .when(problems > 0, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .right_0()
                                        .size(px(7.))
                                        .rounded_full()
                                        .bg(cx.theme().danger),
                                )
                            }),
                    )
                    .child(
                        tool("stripe-terminal", "square-terminal", "Terminal (⌃`)")
                            .selected(panel == Some(Panel::Terminal))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.toggle_terminal(window, cx)),
                            ),
                    ),
            )
    }

    fn render_header(title: impl Into<SharedString>, cx: &App) -> Div {
        h_flex()
            .flex_shrink_0()
            .h(px(32.))
            .px_3()
            .justify_between()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().foreground)
                    .child(title.into()),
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
                .child(tool("reload", "refresh-cw", "Relire le disque").on_click(
                    cx.listener(|this, _, window, cx| this.refresh_from_disk(window, cx)),
                ))
                .child(
                    tool("collapse", "chevrons-down-up", "Tout replier")
                        .on_click(cx.listener(|this, _, _, cx| this.collapse_all(cx))),
                );
        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(Self::render_header("Projet", cx).child(actions))
            .child(div().flex_1().min_h_0().px_1().child(self.render_tree(cx)))
    }

    fn render_tree(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = cx.weak_entity();
        let git = self.git.clone();
        tree(&self.tree, move |ix, entry, _, _, cx| {
            let path = PathBuf::from(entry.item().id.to_string());
            let label = entry.item().label.clone();
            let glyph = match (entry.is_folder(), entry.is_expanded()) {
                (true, true) => icon("folder-open").text_color(cx.theme().muted_foreground),
                (true, false) => icon("folder").text_color(cx.theme().muted_foreground),
                _ => file_icon(&label, cx),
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
            let workspace = workspace.clone();
            let (menu_target, target) = (workspace.clone(), path.clone());
            ListItem::new(ix)
                .rounded_md()
                .pl(px(4. + 14. * entry.depth() as f32))
                .child(
                    h_flex()
                        .id(("row", ix))
                        .w_full()
                        .gap_1p5()
                        .text_sm()
                        .child(div().w(px(14.)).children(chevron))
                        .child(glyph)
                        .child(
                            div()
                                .when_some(color, |d, color| d.text_color(color))
                                .child(label),
                        )
                        .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                            menu_target
                                .update(cx, |this, _| this.target = Some(target.clone()))
                                .ok();
                        })
                        .context_menu(|menu, _, _| {
                            menu.menu("Nouveau fichier…", Box::new(TreeNewFile))
                                .menu("Renommer…", Box::new(TreeRename))
                                .separator()
                                .menu("Copier le chemin", Box::new(TreeCopyPath))
                                .menu("Afficher dans le Finder", Box::new(TreeReveal))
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
        let bar = TabBar::new("tabs")
            .underline()
            .selected_index(self.active)
            .on_click(cx.listener(|this, ix: &usize, window, cx| this.activate(*ix, window, cx)))
            .children(self.tabs.iter().enumerate().map(|(ix, tab)| {
                let name = tab.document.name();
                let mark = if tab.modified { "● " } else { "" };
                let path = tab.document.path().to_path_buf();
                Tab::new()
                    // Le clic droit choisit l'onglet sur lequel le menu agira.
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, window, cx| {
                            this.target = Some(path.clone());
                            this.activate(ix, window, cx);
                        }),
                    )
                    .prefix(div().pl_2().child(file_icon(&name, cx)))
                    .label(format!("{mark}{name}"))
                    .suffix(
                        Button::new(("close-tab", ix))
                            .icon(IconName::Close)
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close(ix, window, cx);
                            })),
                    )
            }));
        div().id("tab-bar").child(bar).context_menu(|menu, _, _| {
            menu.menu("Fermer", Box::new(CloseTab))
                .menu("Fermer les autres", Box::new(CloseOtherTabs))
                .menu("Tout fermer", Box::new(CloseAllTabs))
                .separator()
                .menu("Rouvrir le dernier fermé", Box::new(ReopenTab))
                .separator()
                .menu("Copier le chemin", Box::new(TreeCopyPath))
                .menu("Afficher dans le Finder", Box::new(TreeReveal))
        })
    }

    /// Le chemin du fichier actif, sous les onglets.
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
            .flex_shrink_0()
            .h(px(24.))
            .px_3()
            .gap_1()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .children(parts.into_iter().enumerate().flat_map(|(ix, part)| {
                let separator = (ix > 0).then(|| icon("chevron-right").xsmall().into_any_element());
                let glyph = (ix == last).then(|| file_icon(&part, cx).xsmall().into_any_element());
                separator
                    .into_iter()
                    .chain(glyph)
                    .chain([div().child(part).into_any_element()])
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

    fn render_welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let hint = |label: &'static str, keys: &'static str, cx: &App| {
            h_flex()
                .w(px(320.))
                .justify_between()
                .text_sm()
                .child(div().text_color(cx.theme().muted_foreground).child(label))
                .child(div().text_color(cx.theme().blue).child(keys))
        };
        let recent: Vec<_> = self
            .state
            .recent
            .iter()
            .filter(|p| self.root.is_none() && p.is_dir())
            .take(6)
            .enumerate()
            .map(|(ix, path)| {
                let path = path.clone();
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                h_flex()
                    .id(("recent", ix))
                    .w(px(320.))
                    .px_2()
                    .py_1()
                    .gap_2()
                    .rounded_md()
                    .text_sm()
                    .hover(|d| d.bg(cx.theme().accent))
                    .child(icon("folder").text_color(cx.theme().blue))
                    .child(name)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(path.display().to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.set_root(path.clone(), cx)))
            })
            .collect();
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .child(div().text_2xl().font_weight(FontWeight::BOLD).child("Kiln"))
            .child(
                div()
                    .pb_4()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Un IDE écrit en Rust"),
            )
            .when(self.root.is_none(), |d| {
                d.child(
                    Button::new("welcome-open")
                        .label("Ouvrir un dossier…")
                        .primary()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_folder(&OpenFolder, window, cx)
                        })),
                )
                .when(!recent.is_empty(), |d| {
                    d.child(
                        div()
                            .pt_4()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("PROJETS RÉCENTS"),
                    )
                    .children(recent)
                })
            })
            .when(self.root.is_some(), |d| {
                d.child(hint("Chercher une action", "⇧⌘A", cx))
                    .child(hint("Aller au fichier", "⌘P", cx))
                    .child(hint("Fichiers récents", "⌘E", cx))
                    .child(hint("Chercher dans le projet", "⇧⌘F", cx))
                    .child(hint("Lancer", "⌘R", cx))
                    .child(hint("Déboguer", "⇧⌘D", cx))
            })
    }

    fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tabs.get(self.active);
        let position = tab.map(|tab| {
            let at = tab.editor.read(cx).cursor_position();
            format!("{}:{}", at.line + 1, at.character + 1)
        });
        let language = tab.map(|tab| language_for(tab.document.path()));
        h_flex()
            .flex_shrink_0()
            .h(px(26.))
            .justify_between()
            .px_3()
            .bg(cx.theme().title_bar)
            .border_t_1()
            .border_color(cx.theme().border)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(div().min_w_0().truncate().child(self.status.clone()))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_4()
                    .child(
                        div()
                            .id("problem-count")
                            .on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_panel(Panel::Problems, cx)
                                }),
                            )
                            .child(self.server_status()),
                    )
                    .children(self.line_blame(cx).map(|blame| {
                        div()
                            .max_w(px(420.))
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(blame)
                    }))
                    .children(position.map(|p| {
                        div()
                            .id("position")
                            .child(p)
                            .tooltip(|window, cx| {
                                Tooltip::new("Aller à la ligne (⌘L)").build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, window, cx| this.ask_line(window, cx)))
                    }))
                    .children(language.map(|l| div().child(l)))
                    .when(tab.is_some(), |d| d.child("UTF-8")),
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
                let code = Editor::new(&editor).h_full().bordered(false);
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
                    .child(self.render_tabs(cx))
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .justify_between()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(self.render_breadcrumbs(&path, cx))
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

        let panel: Option<(&str, AnyElement)> = match self.panel {
            Some(Panel::Output) => Some(("Exécution", self.runner.clone().into_any_element())),
            Some(Panel::Tests) => Some(("Tests", self.tests.clone().into_any_element())),
            Some(Panel::Security) => Some(("Sécurité", self.security.clone().into_any_element())),
            Some(Panel::Quality) => Some(("Qualité", self.quality_view.clone().into_any_element())),
            Some(Panel::Replace) => Some(("Remplacer", self.replace.clone().into_any_element())),
            Some(Panel::Docker) => Some(("Docker", self.docker.clone().into_any_element())),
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
                    .child(
                        Self::render_header(title, cx)
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(hide),
                    )
                    .child(div().flex_1().min_h_0().child(panel));
                v_resizable("editor-and-panel")
                    .child(resizable_panel().child(editor))
                    .child(resizable_panel().size(px(320.)).child(panel))
                    .into_any_element()
            }
            None => editor,
        };
        let main = match (&self.conflicts, &self.commit) {
            (Some((view, _)), _) => view.clone().into_any_element(),
            (None, Some((view, _))) => view.clone().into_any_element(),
            (None, None) => self.render_viewer(cx).unwrap_or(main),
        };
        let body = if self.sidebar
            && self.root.is_some()
            && self.commit.is_none()
            && self.conflicts.is_none()
        {
            h_resizable("main")
                .child(
                    resizable_panel()
                        .size(px(270.))
                        .child(self.render_project(cx)),
                )
                .child(resizable_panel().child(main))
                .into_any_element()
        } else {
            main
        };

        let root = v_flex()
            .size_full()
            // Le châssis : plus sombre que le travail, qui flotte dessus dans une carte arrondie.
            .bg(cx.theme().title_bar)
            .text_color(cx.theme().foreground)
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .child(self.render_title(cx))
            .children(self.render_projects(cx))
            .children(self.render_operation_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .pr(px(8.))
                    .pb(px(8.))
                    .gap(px(4.))
                    .child(self.render_stripe(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded(px(12.))
                            .overflow_hidden()
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().background)
                            .child(body),
                    ),
            )
            .child(self.render_status(cx))
            .children(self.palette.as_ref().map(|(palette, _)| {
                h_flex()
                    .absolute()
                    .top(px(60.))
                    .left_0()
                    .right_0()
                    .justify_center()
                    .child(palette.clone())
            }));
        self.register_actions(root, cx)
    }
}
