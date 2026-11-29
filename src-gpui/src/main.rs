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
mod refs;
mod repository;
mod revisions;
mod search;
mod split;
mod ui;

use anyhow::{Context as _, Result};
use data::Catalog;
use gitwave_core::domain::workspace::RepoStatus;
use gpui_kit::{prelude::*, *};
use history::Repository;
use repository::RepoView;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

struct Workbench {
    catalog: Catalog,
    layout: Entity<split::Layout>,
    workspace: usize,
    active: Option<usize>,
    // Entities survive tab switches. A result for Atlas can only update Atlas.
    sessions: HashMap<(usize, usize), Entity<RepoView>>,
    last_repo: HashMap<usize, usize>,
}

impl Workbench {
    fn new(catalog: Catalog, layout: Entity<split::Layout>, cx: &mut Context<Self>) -> Self {
        cx.observe(&layout, |_, _, cx| cx.notify()).detach();
        let mut view = Self {
            catalog,
            layout,
            workspace: 0,
            active: None,
            sessions: HashMap::new(),
            last_repo: HashMap::new(),
        };
        view.select_workspace(0, cx);
        view
    }

    fn select_workspace(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.workspace == index && self.active.is_some() {
            return;
        }
        self.deactivate(cx);
        self.workspace = index;
        self.active = None;
        if let Some(ws) = self.catalog.workspaces.get(index) {
            let index = self
                .last_repo
                .get(&index)
                .copied()
                .or_else(|| {
                    ws.repos.iter().position(|r| {
                        Some(&r.id) == ws.last_active_repo_id.as_ref()
                            && r.status == RepoStatus::Active
                    })
                })
                .or_else(|| ws.repos.iter().position(|r| r.status == RepoStatus::Active));
            if let Some(repo) = index {
                self.select_repo(repo, cx);
            }
        }
        cx.notify();
    }

    fn deactivate(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self
            .active
            .take()
            .and_then(|i| self.sessions.get(&(self.workspace, i)))
        {
            view.update(cx, |v, cx| v.deactivate(cx));
        }
    }

    fn select_repo(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.active == Some(index) {
            return;
        }
        let ws = &self.catalog.workspaces[self.workspace];
        let repo = &ws.repos[index];
        if repo.status == RepoStatus::Missing {
            return;
        }
        self.deactivate(cx);
        let ws = &self.catalog.workspaces[self.workspace];
        let repo = &ws.repos[index];
        self.active = Some(index);
        self.last_repo.insert(self.workspace, index);
        let view = self
            .sessions
            .entry((self.workspace, index))
            .or_insert_with(|| {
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
        let mut tabs = div()
            .id("repos")
            .h(px(33.))
            .flex_none()
            .flex()
            .overflow_x_scroll()
            .border_b_1()
            .border_color(rgb(0xdbdbdd));
        if let Some(ws) = self.catalog.workspaces.get(self.workspace) {
            for (i, repo) in ws.repos.iter().enumerate() {
                let name = repo
                    .nickname
                    .as_deref()
                    .or_else(|| Path::new(&repo.path).file_name()?.to_str())
                    .unwrap_or(&repo.path);
                tabs = tabs.child(
                    div()
                        .id(("repo", i))
                        .flex_none()
                        .px_4()
                        .h_full()
                        .flex()
                        .items_center()
                        .when(self.active == Some(i), |d| {
                            d.border_b_2().border_color(rgb(0x007aff))
                        })
                        .child(name.to_owned())
                        .on_click(cx.listener(move |view, _, _, cx| view.select_repo(i, cx))),
                );
            }
        }
        let mut toolbar = div()
            .h(px(40.))
            .flex()
            .items_center()
            .px_2()
            .gap_2()
            .flex_none()
            .border_b_1()
            .border_color(rgb(0xdbdbdd));
        for (i, ws) in self.catalog.workspaces.iter().enumerate() {
            toolbar = toolbar.child(
                div()
                    .id(("workspace", i))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .when(i == self.workspace, |d| {
                        d.border_1().border_color(rgb(0xcbcbcf))
                    })
                    .child(ws.name.clone())
                    .on_click(cx.listener(move |view, _, _, cx| view.select_workspace(i, cx))),
            );
        }
        let active = self
            .active
            .and_then(|i| self.sessions.get(&(self.workspace, i)))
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
            .when(!self.catalog.workspaces.is_empty(), |d| d.child(tabs))
            .child(div().flex_1().min_h_0().bg(rgb(0xf8f8f8)).map(|panel| {
                match active {
                    Some(history) => panel.child(history),
                    None if self.catalog.workspaces.is_empty() => {
                        panel.child(empty::workbench(&self.layout, window, cx))
                    }
                    None => panel
                        .flex()
                        .items_center()
                        .justify_center()
                        .child("No repository selected"),
                }
            }))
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
    let layout = split::Layout::load().unwrap_or_else(|error| {
        eprintln!("Open preview preferences: {error}");
        split::Layout::default()
    });
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            ui::init(cx);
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
                let layout = cx.new(|_| layout);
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
