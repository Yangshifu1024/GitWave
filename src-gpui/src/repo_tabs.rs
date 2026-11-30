//! The repository tab strip keeps the active item in view and pages through overflow.
use crate::{
    Workbench, catalog_remove, commit_header, context_menu, data, history::icon, locale,
    repository_relink,
};
use gitwave_core::domain::workspace::{RepoStatus, Workspace};
use gpui_kit::{
    component::{WindowExt, tooltip::Tooltip},
    prelude::*,
    *,
};
use std::{collections::HashSet, path::Path, time::Instant};

struct Motion {
    start: Instant,
    from: Pixels,
    to: Pixels,
}

enum RepoMenuItems {
    Available(context_menu::Menu<1>),
    Missing(context_menu::Menu<2>),
}

#[derive(Clone, Copy)]
enum RepoAction {
    Remove,
    Relink,
}

struct RepoMenu {
    menu: RepoMenuItems,
    workspace: String,
    repo: String,
    label: SharedString,
    restore_focus: Option<FocusHandle>,
}

#[derive(Default)]
pub(super) struct RepoTabs {
    scroll: ScrollHandle,
    // Only rebuild the overlay when an overflow edge appears or disappears.
    edges: [bool; 2],
    motion: Option<Motion>,
    visited: HashSet<usize>,
    restore_offset: Option<Pixels>,
    reveal_repo: Option<String>,
    menu: Option<RepoMenu>,
}

impl RepoTabs {
    pub fn enter(&mut self, index: usize) {
        self.restore_offset = self
            .visited
            .contains(&index)
            .then(|| self.scroll.offset().x);
        self.motion = None;
        self.reveal_repo = None;
        self.menu = None;
        self.edges = [false; 2];
        self.scroll = ScrollHandle::new();
    }

    pub fn loaded(&mut self, index: usize) {
        self.visited.insert(index);
    }

    pub fn reveal_when_ready(&mut self, id: String) {
        self.reveal_repo = Some(id);
    }

    pub fn remove_workspace(&mut self, removed: usize) {
        self.visited = self
            .visited
            .drain()
            .filter_map(|index| data::workspace_index_after_removal(index, removed))
            .collect();
    }

    pub fn clear_menu(&mut self) {
        self.menu = None;
    }

    fn move_to(&mut self, x: Pixels) {
        self.motion = None;
        let to = x.clamp(-self.scroll.max_offset().x, px(0.));
        let from = self.scroll.offset().x;
        if to != from {
            self.motion = Some(Motion {
                start: Instant::now(),
                from,
                to,
            });
        }
    }

    fn reveal(&mut self, i: usize, keyboard: bool) {
        self.motion = None;
        let Some(item) = self.scroll.bounds_for_item(i) else {
            return;
        };
        let viewport = self.scroll.bounds();
        let offset = self.scroll.offset().x;
        if item.left() + offset < viewport.left() {
            self.move_to(viewport.left() - item.left());
        } else if item.right() + offset > viewport.right() {
            self.move_to(if keyboard {
                viewport.left() - item.left()
            } else {
                viewport.right() - item.right()
            });
        }
    }

    fn tick(&mut self, window: &Window) {
        if let Some(motion) = &self.motion {
            // GTK's measured 960px page step has a short onset and eases out.
            let t = ((motion.start.elapsed().as_secs_f32() - 0.024) / 0.188).clamp(0., 1.);
            let progress = 1. - (1. - t).powi(3);
            self.scroll.set_offset(point(
                motion.from + (motion.to - motion.from) * progress,
                px(0.),
            ));
            if t >= 1. {
                self.motion = None;
            } else {
                window.request_animation_frame();
            }
        }
    }
}

impl Workbench {
    fn tab_by_id(&self, workspace: &str, repo: &str) -> Option<(&Workspace, usize)> {
        if self.opening.is_some() {
            return None;
        }
        let selected = &self.catalog.workspaces[self.workspace?];
        if selected.id != workspace {
            return None;
        }
        Some((
            selected,
            selected.repos.iter().position(|item| item.id == repo)?,
        ))
    }

    fn close_repo_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.tabs.menu.take() {
            if let Some(focus) = menu.restore_focus {
                focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn render_repo_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let selected = self.tabs.menu.as_ref()?;
        self.tab_by_id(&selected.workspace, &selected.repo)?;
        let close = cx.weak_entity();
        let action = close.clone();
        let workspace = selected.workspace.clone();
        let repo = selected.repo.clone();
        let close = move |window: &mut Window, cx: &mut App| {
            _ = close.update(cx, |view, cx| view.close_repo_menu(window, cx));
        };
        let apply = move |command, window: &mut Window, cx: &mut App| {
            if let Some(owner) = action.upgrade() {
                owner.update(cx, |view, cx| view.close_repo_menu(window, cx));
                match command {
                    RepoAction::Remove => {
                        catalog_remove::open_repository(&owner, &workspace, &repo, window, cx)
                    }
                    RepoAction::Relink => {
                        repository_relink::open(&owner, &workspace, &repo, window, cx)
                    }
                }
            }
        };
        let remove = context_menu::Item {
            action: RepoAction::Remove,
            label: locale::common("remove").into(),
            icon: "trash",
            enabled: true,
            dangerous: true,
            disabled_hint: None,
            separator_before: false,
        };
        let label = selected.label.clone();
        let id = "repository-tab-menu";
        Some(match &selected.menu {
            RepoMenuItems::Available(menu) => menu.render(id, label, [remove], close, apply),
            RepoMenuItems::Missing(menu) => menu.render(
                id,
                label,
                [
                    context_menu::Item {
                        action: RepoAction::Relink,
                        label: locale::workspace("menu.relink").into(),
                        icon: "folder-open",
                        enabled: true,
                        dangerous: false,
                        disabled_hint: None,
                        separator_before: false,
                    },
                    remove,
                ],
                close,
                apply,
            ),
        })
    }

    pub(super) fn repo_tabs(&mut self, window: &Window, cx: &Context<Self>) -> Div {
        self.tabs.tick(window);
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
            .track_scroll(&self.tabs.scroll)
            .overflow_x_scroll()
            .border_b_1()
            .border_color(rgb(0xdbdbdd));
        if let Some(ws) = self
            .workspace
            .filter(|_| self.opening.is_none())
            .map(|i| &self.catalog.workspaces[i])
        {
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
                let keyboard = (ws.id.clone(), repo.id.clone());
                let click = keyboard.clone();
                let menu = keyboard.clone();
                let menu_label = SharedString::from(name.to_owned());
                tabs = tabs.child(
                    gpui_kit::base::Tab::new(SharedString::from(format!("repo-{}", repo.id)))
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
                            let Some((workspace, i)) = view.tab_by_id(&keyboard.0, &keyboard.1)
                            else {
                                return;
                            };
                            let count = workspace.repos.len();
                            let rtl = gpui_kit::base::LayoutDirection::global(cx).is_rtl();
                            let next = match event.keystroke.key.as_str() {
                                "left" if rtl => (i + 1) % count,
                                "right" if !rtl => (i + 1) % count,
                                "left" | "right" => i.checked_sub(1).unwrap_or(count - 1),
                                "home" => 0,
                                "end" => count - 1,
                                _ => return,
                            };
                            view.tabs.reveal(next, true);
                            cx.notify();
                            view.select_repo(next, cx);
                        }))
                        .when(self.catalog.editable, |tab| {
                            tab.on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                                    if window.has_active_dialog(cx)
                                        || view.tab_by_id(&menu.0, &menu.1).is_none()
                                    {
                                        return;
                                    }
                                    view.close_workspace_menu(window, cx);
                                    if let Some(active) = view.active_repo().cloned() {
                                        active.update(cx, |view, cx| view.clear_history_menu(cx));
                                    }
                                    let restore_focus = window.focused(cx);
                                    view.tabs.menu = Some(RepoMenu {
                                        menu: if missing {
                                            RepoMenuItems::Missing(context_menu::Menu::open(
                                                event.position,
                                                window,
                                                cx,
                                            ))
                                        } else {
                                            RepoMenuItems::Available(context_menu::Menu::open(
                                                event.position,
                                                window,
                                                cx,
                                            ))
                                        },
                                        workspace: menu.0.clone(),
                                        repo: menu.1.clone(),
                                        label: menu_label.clone(),
                                        restore_focus,
                                    });
                                    window.prevent_default();
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                        })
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
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some((_, index)) = view.tab_by_id(&click.0, &click.1) {
                                view.tabs.reveal(index, false);
                                cx.notify();
                                view.select_repo(index, cx);
                            }
                        })),
                );
            }
        }
        let entity = cx.weak_entity();
        let wheel_view = cx.weak_entity();
        let wheel = canvas(
            |bounds, w, _| w.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, w, _| {
                w.on_mouse_event(move |event: &ScrollEvent, phase, w, cx| {
                    if !phase.capture() || !hitbox.should_handle_scroll(w) {
                        return;
                    }
                    let delta = match event.delta {
                        // GPUI X11 sends three lines for a discrete wheel notch.
                        // WebKitGTK scales that notch to the original viewport axis.
                        ScrollDelta::Lines(d) if cx.compositor_name() == "X11" => {
                            let size = w.viewport_size();
                            let (value, dimension) = if d.x != 0. {
                                (
                                    d.x,
                                    if event.modifiers.shift {
                                        size.height
                                    } else {
                                        size.width
                                    },
                                )
                            } else {
                                (d.y, size.height)
                            };
                            px(value / 3. * f32::from(dimension).powf(2. / 3.).floor())
                        }
                        other => {
                            let d = other.pixel_delta(px(16.));
                            if d.x != px(0.) { d.x } else { d.y }
                        }
                    };
                    _ = wheel_view.update(cx, |v, cx| {
                        v.tabs.motion = None;
                        let scroll = &v.tabs.scroll;
                        let x = (scroll.offset().x + delta).clamp(-scroll.max_offset().x, px(0.));
                        scroll.set_offset(point(x, px(0.)));
                        cx.notify();
                    });
                    w.prevent_default();
                    cx.stop_propagation();
                });
            },
        )
        .absolute()
        .inset_0();
        let strip = div()
            .relative()
            .flex_none()
            .child(tabs)
            .child(wheel)
            .on_children_prepainted(move |_, w, cx| {
                let entity = entity.clone();
                // The scroll range can change during layout, including when a previous
                // workspace's tab list is replaced with a shorter one in this frame.
                w.defer(cx, move |_, cx| {
                    _ = entity.update(cx, |view, cx| {
                        let scroll = view.tabs.scroll.clone();
                        if view.opening.is_none()
                            && let Some(offset) = view.tabs.restore_offset.take()
                        {
                            let x = offset.clamp(-scroll.max_offset().x, px(0.));
                            if scroll.offset().x != x {
                                scroll.set_offset(point(x, px(0.)));
                                cx.notify();
                            }
                        }
                        if view.opening.is_none()
                            && let Some(id) = view.tabs.reveal_repo.take()
                            && let Some(index) = view.active
                            && let Some(workspace) = view.workspace
                            && view.catalog.workspaces[workspace].repos[index].id == id
                            && scroll.bounds_for_item(index).is_some()
                        {
                            view.tabs.reveal(index, false);
                            cx.notify();
                        }
                        let x = -scroll.offset().x;
                        let edges = [x > px(0.), x < scroll.max_offset().x - px(1.)];
                        if view.tabs.edges != edges {
                            view.tabs.edges = edges;
                            cx.notify();
                        }
                    });
                });
            });
        strip.children(
            self.tabs
                .edges
                .into_iter()
                .enumerate()
                .filter(|(_, show)| *show)
                .map(|(side, _)| {
                    let left = side == 0;
                    let fade = linear_gradient(
                        if left { 90. } else { 270. },
                        linear_color_stop(rgb(0xececee), 0.),
                        linear_color_stop(rgba(0xececee00), 1.),
                    );
                    div()
                        .absolute()
                        .top_0()
                        .bottom(px(1.))
                        .w(px(64.))
                        .when(left, |d| d.left_0())
                        .when(!left, |d| d.right_0())
                        .bg(fade)
                        .child(
                            gpui_kit::base::Button::new(if left {
                                "scroll-tabs-left"
                            } else {
                                "scroll-tabs-right"
                            })
                            .accessibility_label(if left {
                                "Scroll tabs left"
                            } else {
                                "Scroll tabs right"
                            })
                            .tab_stop(false)
                            .absolute()
                            .top(px(8.))
                            .size(px(16.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(left, |d| d.left(px(4.)))
                            .when(!left, |d| d.right(px(4.)))
                            .cursor_pointer()
                            .block_mouse_except_scroll()
                            .hover(|d| d.opacity(0.7))
                            .child(icon(
                                if left {
                                    "chevron-left"
                                } else {
                                    "chevron-right"
                                },
                                16.,
                            ))
                            .on_click(cx.listener(
                                move |v, _, _, cx| {
                                    let step = v.tabs.scroll.bounds().size.width * 0.8;
                                    let target =
                                        v.tabs.scroll.offset().x + if left { step } else { -step };
                                    v.tabs.move_to(target);
                                    cx.notify();
                                },
                            )),
                        )
                }),
        )
    }
}
