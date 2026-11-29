#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commit_header;
mod composer;
mod conflicts;
mod data;
mod diff;
mod discard;
mod empty;
mod fetch_auth;
mod file_context;
mod file_selection;
mod files;
mod fonts;
mod gitignore_editor;
mod graph;
mod health;
mod history;
mod history_time;
mod ignore;
mod locale;
mod partial_stage;
mod preferences;
mod pull_dialog;
mod refs;
mod repo_tabs;
mod repository;
mod revisions;
mod search;
mod split;
mod status;
mod ui;
mod workspace_menu;

use anyhow::{Context as _, Result};
use data::Catalog;
use gitwave_core::domain::workspace::RepoStatus;
use gpui_kit::{prelude::*, *};
use history::Repository;
use repository::RepoView;
use std::{collections::HashMap, path::PathBuf};

struct Workbench {
    menu: workspace_menu::WorkspaceMenu,
    sections: empty::Sections,
    tabs: repo_tabs::RepoTabs,
    catalog: Catalog,
    layout: Entity<split::Layout>,
    workspace: Option<usize>,
    active: Option<usize>,
    opening: Option<Task<()>>,
    // Entities survive tab switches. A result for Atlas can only update Atlas.
    sessions: HashMap<(usize, usize), Entity<RepoView>>,
}

impl Workbench {
    fn new(catalog: Catalog, layout: Entity<split::Layout>, cx: &mut Context<Self>) -> Self {
        cx.observe(&layout, |_, _, cx| cx.notify()).detach();
        let saved = layout
            .read(cx)
            .prefs
            .last_workspace
            .as_ref()
            .and_then(|id| catalog.workspaces.iter().position(|ws| &ws.id == id));
        let mut view = Self {
            sections: Default::default(),
            tabs: Default::default(),
            menu: workspace_menu::WorkspaceMenu::new(catalog.workspaces.len(), cx),
            catalog,
            layout,
            workspace: None,
            active: None,
            opening: None,
            sessions: HashMap::new(),
        };
        if let Some(index) = saved {
            view.select_workspace(index, cx);
        }
        view
    }

    fn select_workspace(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.workspace == Some(index) && (self.opening.is_some() || self.active.is_some()) {
            return;
        }
        self.deactivate(cx);
        self.tabs.enter(index);
        self.workspace = Some(index);
        let ws = &self.catalog.workspaces[index];
        let target = self
            .layout
            .read(cx)
            .prefs
            .last_repo(&ws.id)
            .or(ws.last_active_repo_id.as_deref())
            .map(str::to_owned);
        self.layout.update(cx, |layout, _| {
            layout.prefs.remember(&ws.id, target.as_deref())
        });
        let paths: Vec<_> = ws.repos.iter().map(|r| r.path.clone()).collect();
        let executor = cx.background_executor().clone();
        // A switch cancels this task and leaves at most one path check in flight.
        self.opening = Some(cx.spawn(async move |this, cx| {
            let mut presence = Vec::with_capacity(paths.len());
            for path in paths {
                presence.push(
                    executor
                        .spawn(async move { data::repo_status(&path) })
                        .await,
                );
            }
            _ = this.update(cx, |v, cx| {
                v.opening = None;
                v.tabs.loaded(index);
                let ws = &mut v.catalog.workspaces[index];
                for (repo, status) in ws.repos.iter_mut().zip(presence) {
                    repo.status = status;
                }
                if let Some(repo) = data::restored_repo(&ws.repos, target.as_deref()) {
                    v.select_repo(repo, cx);
                } else {
                    v.layout
                        .update(cx, |layout, _| layout.prefs.remember(&ws.id, None));
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn deactivate(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self
            .active
            .take()
            .and_then(|i| self.sessions.get(&(self.workspace?, i)))
        {
            view.update(cx, |v, cx| v.deactivate(cx));
            if self.layout.read(cx).focused {
                self.layout.update(cx, |layout, cx| {
                    layout.focused = false;
                    cx.notify();
                });
            }
        }
    }

    fn select_repo(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.active == Some(index) {
            return;
        }
        let Some(workspace) = self.workspace else {
            return;
        };
        let ws = &self.catalog.workspaces[workspace];
        let repo = &ws.repos[index];
        if repo.status == RepoStatus::Missing {
            return;
        }
        self.deactivate(cx);
        let ws = &self.catalog.workspaces[workspace];
        let repo = &ws.repos[index];
        self.active = Some(index);
        self.layout.update(cx, |layout, _| {
            layout.prefs.remember(&ws.id, Some(&repo.id))
        });
        let view = self.sessions.entry((workspace, index)).or_insert_with(|| {
            let target = Repository {
                core: self.catalog.context.clone(),
                workspace: ws.id.clone(),
                repo: repo.id.clone(),
            };
            let label = repo
                .nickname
                .as_deref()
                .filter(|name| !name.is_empty())
                .unwrap_or(&repo.path)
                .to_owned();
            let view = cx.new(|cx| RepoView::new(target, label, self.layout.clone(), cx));
            let conflicts = view.read(cx).conflicts().clone();
            cx.observe(&conflicts, |_, _, cx| cx.notify()).detach();
            view
        });
        view.update(cx, |v, cx| v.activate(cx));
        cx.notify();
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self
            .active
            .and_then(|i| self.sessions.get(&(self.workspace?, i)))
            .cloned();
        let fetch_target = active.clone();
        let sync_busy = status::is_sync_busy(cx);
        let pull_target = active.clone();
        let behind = active.as_ref().and_then(|view| view.read(cx).pull_behind());
        let pull_disabled =
            sync_busy || !active.as_ref().is_some_and(|view| view.read(cx).can_pull());
        let fetch_label = locale::sync("fetch");
        let toolbar = div()
            .h(px(40.))
            .flex()
            .items_center()
            .px_2()
            .flex_none()
            .border_b_1()
            .border_color(rgb(0xdbdbdd))
            .child(self.workspace_menu(window, cx))
            .child(div().flex_1())
            .child(
                // Preserve the Push slot in the reference toolbar.
                div()
                    .mr(px(108.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .rounded_l(px(6.))
                    .border_1()
                    .border_color(rgb(0xdbdbdd))
                    .child(
                        gpui_kit::base::Button::new("fetch")
                            .accessibility_label(fetch_label)
                            .disabled(fetch_target.is_none() || sync_busy)
                            .when(fetch_target.is_none() || sync_busy, |button| {
                                button.opacity(0.4)
                            })
                            .h(px(28.))
                            .px(px(10.))
                            .rounded_l(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(0x55555b))
                            .hover(|button| button.bg(rgb(0xdfdfdf)).text_color(rgb(0x1b1b1d)))
                            .focus_visible(|button| button.bg(rgb(0xdbeaf7)))
                            .child(history::icon("arrow-down-up", 14.))
                            .child(fetch_label)
                            .on_click(move |_, window, cx| {
                                if let Some(view) = &fetch_target {
                                    view.update(cx, |repo, cx| repo.fetch(window, cx));
                                }
                            }),
                    )
                    .child(
                        gpui_kit::base::Button::new("pull")
                            .accessibility_label(locale::sync("pull"))
                            .disabled(pull_disabled)
                            .when(pull_disabled, |button| button.opacity(0.4))
                            .h(px(28.))
                            .w(px(102.))
                            .px(px(10.))
                            .border_l_1()
                            .border_color(rgb(0xdbdbdd))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(0x55555b))
                            .hover(|button| button.bg(rgb(0xdfdfdf)).text_color(rgb(0x1b1b1d)))
                            .focus_visible(|button| button.bg(rgb(0xdbeaf7)))
                            .child(history::icon("arrow-down", 14.))
                            .child(locale::sync("pull"))
                            .child(
                                div().flex_1().text_center().children(
                                    behind
                                        .filter(|count| *count > 0)
                                        .map(|count| format!("({count})")),
                                ),
                            )
                            .on_click(move |_, window, cx| {
                                if let Some(view) = &pull_target {
                                    view.update(cx, |repo, cx| repo.open_pull(window, cx));
                                }
                            }),
                    ),
            );
        let tabs = self.workspace.map(|_| self.repo_tabs(window, cx));
        let merge_banner = active
            .as_ref()
            .and_then(|view| conflicts::banner(view.read(cx).conflicts(), cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0xececee))
            // The reference document aligns English and Chinese UI text to the left.
            // Keep the Kit input widget’s locale-sensitive cursor movement.
            .text_left()
            .text_size(px(12.))
            .text_color(rgb(0x1b1b1d))
            .child(toolbar)
            .children(merge_banner)
            .children(tabs)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .bg(rgb(0xf8f8f8))
                    .map(|panel| match active {
                        Some(history) => panel.child(history),
                        None => panel.child(empty::workbench(self, window, cx)),
                    }),
            )
            .children(self.workspace_menu_backdrop(cx))
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let database = args
        .next()
        .map(PathBuf::from)
        .context("Usage: gitwave-gpui <path-to-copied-state.db>")?;
    anyhow::ensure!(
        args.next().is_none(),
        "Expected one Workspace database path"
    );
    let catalog = data::open(&database)
        .with_context(|| format!("Open Workspace database {}", database.display()))?;
    let prefs = preferences::Preferences::load(&database).unwrap_or_else(|error| {
        eprintln!("Open preview preferences: {error}");
        preferences::Preferences::default()
    });
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            conflicts::init(cx);
            discard::init(cx);
            gitignore_editor::init(cx);
            ui::init(cx);
            status::init(cx);
            workspace_menu::init(cx);
            fonts::register(cx).expect("register bundled workbench fonts");
            gpui_kit::component::Theme::global_mut(cx).colors.overlay = hsla(0., 0., 0., 0.38);
            let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1024.), px(768.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("GitWave · GPUI Preview".into()),
                    ..Default::default()
                }),
                app_id: Some("desktop.gitwave.work.gpui-preview".into()),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |_, cx| {
                let layout = cx.new(|_| split::Layout {
                    prefs,
                    ..Default::default()
                });
                cx.new(|cx| Workbench::new(catalog, layout, cx))
            })
            .expect("open preview window");
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
    Ok(())
}
