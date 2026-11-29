#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commit_header;
mod data;
mod diff;
mod empty;
mod file_selection;
mod files;
mod fonts;
mod graph;
mod history;
mod history_time;
mod locale;
mod preferences;
mod refs;
mod repository;
mod revisions;
mod search;
mod split;
mod ui;
mod workspace_menu;

use anyhow::{Context as _, Result};
use data::Catalog;
use gitwave_core::domain::workspace::RepoStatus;
use gpui_kit::{component::tooltip::Tooltip, prelude::*, *};
use history::Repository;
use repository::RepoView;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

struct Workbench {
    menu: workspace_menu::WorkspaceMenu,
    sections: empty::Sections,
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
            cx.new(|cx| RepoView::new(target, self.layout.clone(), cx))
        });
        view.update(cx, |v, cx| v.activate(cx));
        cx.notify();
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut tabs = gpui_kit::base::Tabs::new("repos")
            .h(px(
                if self
                    .workspace
                    .is_some_and(|i| self.catalog.workspaces[i].repos.is_empty())
                {
                    21.
                } else {
                    33.
                },
            ))
            .flex_none()
            .flex()
            .overflow_x_scroll()
            .border_b_1()
            .border_color(rgb(0xdbdbdd));
        if let Some(ws) = self
            .workspace
            .filter(|_| self.opening.is_none())
            .map(|i| &self.catalog.workspaces[i])
        {
            let count = ws.repos.len();
            for (i, repo) in ws.repos.iter().enumerate() {
                let name = repo
                    .nickname
                    .as_deref()
                    .or_else(|| Path::new(&repo.path).file_name()?.to_str())
                    .unwrap_or(&repo.path);
                let missing = repo.status == RepoStatus::Missing;
                let label = if missing {
                    format!(
                        "{name} {}",
                        if commit_header::chinese_ui() {
                            "缺失"
                        } else {
                            "missing"
                        }
                    )
                } else {
                    name.to_owned()
                };
                let tooltip = if missing && commit_header::chinese_ui() {
                    format!("{name} —— 路径缺失，右键可重新关联")
                } else if missing {
                    format!("{name} — missing, right-click to relink")
                } else {
                    repo.path.clone()
                };
                tabs = tabs.child(
                    gpui_kit::base::Tab::new(("repo", i))
                        .selected(self.active == Some(i))
                        .accessibility_label(label)
                        .flex_none()
                        .px_4()
                        .h_full()
                        .flex()
                        .items_center()
                        .border_b_2()
                        .border_color(transparent_black())
                        .when(self.active == Some(i), |d| {
                            d.border_color(rgb(0x0485f7))
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .when(missing, |d| d.opacity(0.6))
                        .child(div().max_w(px(192.)).truncate().child(name.to_owned()))
                        .tooltip(move |w, cx| Tooltip::new(tooltip.clone()).build(w, cx))
                        // Kit moves focus in the enclosing list. The reference also
                        // activates an available repository when the arrow key lands.
                        .on_key_down(cx.listener(move |view, event: &KeyDownEvent, _, cx| {
                            if event.keystroke.modifiers.modified() {
                                return;
                            }
                            let rtl = gpui_kit::base::LayoutDirection::global(cx).is_rtl();
                            let next = match event.keystroke.key.as_str() {
                                "left" if rtl => (i + 1) % count,
                                "right" if !rtl => (i + 1) % count,
                                "left" | "right" => i.checked_sub(1).unwrap_or(count - 1),
                                "home" => 0,
                                "end" => count - 1,
                                _ => return,
                            };
                            view.select_repo(next, cx);
                        }))
                        .when(missing, |d| {
                            d.child(
                                div()
                                    .ml(px(6.))
                                    .relative()
                                    .left(px(1.))
                                    .size(px(6.))
                                    .rounded_full()
                                    .bg(rgb(0xf5a524)),
                            )
                        })
                        .on_click(cx.listener(move |view, _, _, cx| view.select_repo(i, cx))),
                );
            }
        }
        let toolbar = div()
            .h(px(40.))
            .flex()
            .items_center()
            .px_2()
            .flex_none()
            .border_b_1()
            .border_color(rgb(0xdbdbdd))
            .child(self.workspace_menu(window, cx));
        let active = self
            .active
            .and_then(|i| self.sessions.get(&(self.workspace?, i)))
            .cloned();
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
            .when(self.workspace.is_some(), |d| d.child(tabs))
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
            ui::init(cx);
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
