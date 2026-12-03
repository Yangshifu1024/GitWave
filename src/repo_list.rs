//! The workspace repository list keeps the active item in view and supports reordering.
use crate::{
    Workbench, catalog_remove, commit_header, context_menu, history::icon, locale,
    repository_relink, status,
};
use gitwave_core::{
    application::use_cases::reorder_repos,
    domain::workspace::{RepoStatus, Workspace},
};
use gpui_kit::{
    component::{WindowExt, tooltip::Tooltip},
    prelude::*,
    *,
};
use std::{collections::HashMap, path::Path};

enum RepoMenuItems {
    Available(context_menu::Menu<3>),
    Missing(context_menu::Menu<4>),
}

#[derive(Clone, Copy)]
enum RepoAction {
    MoveUp,
    MoveDown,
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

struct RepoDrag {
    workspace: String,
    repo: String,
    start_y: Pixels,
    order: Option<Vec<String>>,
    cancelled: bool,
}

#[derive(Default)]
pub(super) struct RepoList {
    scroll: ScrollHandle,
    reveal_repo: Option<String>,
    menu: Option<RepoMenu>,
    drag: Option<RepoDrag>,
    pending_order: Option<(String, Vec<String>)>,
}

fn reorder_destination(
    source: usize,
    count: usize,
    pointer: Pixels,
    row_center: impl Fn(usize) -> Option<Pixels>,
) -> Option<usize> {
    // Leave the item in place until the pointer passes another row's midpoint.
    (0..source)
        .find(|&i| row_center(i).is_some_and(|center| pointer < center))
        .or_else(|| {
            (source + 1..count).rfind(|&i| row_center(i).is_some_and(|center| pointer > center))
        })
}

impl RepoList {
    pub(super) fn enter(&mut self) {
        self.reveal_repo = None;
        self.menu = None;
        self.drag = None;
        self.scroll = ScrollHandle::new();
    }

    pub(super) fn reveal_when_ready(&mut self, id: String) {
        self.reveal_repo = Some(id);
    }

    pub fn clear_menu(&mut self) {
        self.menu = None;
    }

    pub(super) fn cancel_drag(&mut self) -> bool {
        if let Some(drag) = &mut self.drag
            && !drag.cancelled
        {
            drag.cancelled = true;
            drag.order = None;
            return true;
        }
        false
    }

    fn display_indices(&self, workspace: &Workspace) -> Vec<usize> {
        let mut indices: Vec<_> = (0..workspace.repos.len()).collect();
        let preview = self
            .drag
            .as_ref()
            .filter(|drag| drag.workspace == workspace.id)
            .and_then(|drag| drag.order.as_ref())
            .or_else(|| {
                self.pending_order
                    .as_ref()
                    .filter(|(id, _)| id == &workspace.id)
                    .map(|(_, order)| order)
            });
        if let Some(order) = preview {
            let ranks: HashMap<_, _> = order
                .iter()
                .enumerate()
                .map(|(i, id)| (id.as_str(), i))
                .collect();
            indices.sort_by_key(|&index| {
                ranks
                    .get(workspace.repos[index].id.as_str())
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        }
        indices
    }

    fn visible_index(&self, workspace: &Workspace, index: usize) -> Option<usize> {
        self.display_indices(workspace)
            .iter()
            .position(|&i| i == index)
    }
}

impl Workbench {
    fn listed_repo(&self, workspace: &str, repo: &str) -> Option<(&Workspace, usize)> {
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
        if let Some(menu) = self.repo_list.menu.take() {
            if let Some(focus) = menu.restore_focus {
                focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn render_repo_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let selected = self.repo_list.menu.as_ref()?;
        let (entry, index) = self.listed_repo(&selected.workspace, &selected.repo)?;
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
                    RepoAction::MoveUp | RepoAction::MoveDown => {
                        owner.update(cx, |view, cx| {
                            let Some((entry, index)) = view.listed_repo(&workspace, &repo) else {
                                return;
                            };
                            let next = if matches!(command, RepoAction::MoveUp) {
                                index.checked_sub(1)
                            } else {
                                (index + 1 < entry.repos.len()).then_some(index + 1)
                            };
                            if let Some(next) = next {
                                let mut order: Vec<_> =
                                    entry.repos.iter().map(|repo| repo.id.clone()).collect();
                                order.swap(index, next);
                                view.save_repo_order(workspace.clone(), order, window, cx);
                            }
                        });
                    }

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
            separator_before: true,
        };
        let move_item = |action, key: &str, icon, enabled| context_menu::Item {
            action,
            label: key.into(),
            icon,
            enabled: enabled && self.repo_list.pending_order.is_none(),
            dangerous: false,
            disabled_hint: None,
            separator_before: false,
        };
        let up = move_item(
            RepoAction::MoveUp,
            locale::label("Move up", "上移"),
            "arrow-up",
            index > 0,
        );
        let down = move_item(
            RepoAction::MoveDown,
            locale::label("Move down", "下移"),
            "arrow-down",
            index + 1 < entry.repos.len(),
        );
        let label = selected.label.clone();
        let id = "repository-list-menu";
        Some(match &selected.menu {
            RepoMenuItems::Available(menu) => {
                menu.render(id, label, [up, down, remove], close, apply)
            }
            RepoMenuItems::Missing(menu) => menu.render(
                id,
                label,
                [
                    up,
                    down,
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

    fn save_repo_order(
        &mut self,
        workspace: String,
        order: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.repo_list.pending_order.is_some() {
            return;
        }
        self.repo_list.pending_order = Some((workspace.clone(), order.clone()));
        cx.notify();
        let core = self.catalog.context.clone();
        let target = workspace.clone();
        let save = cx.background_executor().spawn(async move {
            reorder_repos(&core, target, order.clone())?;
            Ok::<_, gitwave_core::domain::error::AppError>(order)
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = save.await;
            _ = view.update_in(cx, |view, _, cx| {
                view.repo_list.pending_order = None;
                match result {
                    Ok(order) => view.apply_repo_order(&workspace, &order),
                    Err(error)
                        if view.workspace.is_some_and(|index| {
                            view.catalog.workspaces[index].id == workspace
                        }) =>
                    {
                        status::notice(locale::app_error(&error), false, cx);
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_repo_order(&mut self, workspace: &str, order: &[String]) {
        let Some(index) = self
            .catalog
            .workspaces
            .iter()
            .position(|item| item.id == workspace)
        else {
            return;
        };
        let entry = &mut self.catalog.workspaces[index];
        let active = (self.workspace == Some(index))
            .then(|| {
                self.active
                    .and_then(|active| entry.repos.get(active))
                    .map(|repo| repo.id.clone())
            })
            .flatten();
        let ranks: HashMap<_, _> = order
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        entry
            .repos
            .sort_by_key(|repo| ranks.get(repo.id.as_str()).copied().unwrap_or(usize::MAX));
        if let Some(id) = active {
            self.active = entry.repos.iter().position(|repo| repo.id == id);
            self.repo_list.reveal_when_ready(id);
        }
    }

    fn press_repo(&mut self, position: Point<Pixels>) {
        if !self.catalog.editable
            || self.opening.is_some()
            || self.repo_list.pending_order.is_some()
            || self.repo_list.menu.is_some()
        {
            return;
        }
        let Some(workspace) = self.workspace.map(|i| &self.catalog.workspaces[i]) else {
            return;
        };
        let scroll = &self.repo_list.scroll;
        let viewport = scroll.bounds();
        if !viewport.contains(&position) {
            return;
        }
        let content_position = position - scroll.offset();
        let Some(repo) = workspace
            .repos
            .iter()
            .enumerate()
            .find_map(|(index, repo)| {
                scroll
                    .bounds_for_item(index)
                    .filter(|bounds| bounds.contains(&content_position))
                    .map(|_| repo)
            })
        else {
            return;
        };
        self.repo_list.drag = Some(RepoDrag {
            workspace: workspace.id.clone(),
            repo: repo.id.clone(),
            start_y: position.y,
            order: None,
            cancelled: false,
        });
    }

    fn drag_repo(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(mut drag) = self.repo_list.drag.take() else {
            return;
        };
        let Some((workspace, source)) = self.listed_repo(&drag.workspace, &drag.repo) else {
            return;
        };
        if drag.order.is_none() {
            if f32::from(position.y - drag.start_y).abs() < 5. {
                self.repo_list.drag = Some(drag);
                return;
            }
            drag.order = Some(workspace.repos.iter().map(|repo| repo.id.clone()).collect());
            self.select_repo(source, cx);
        }
        let order = drag.order.as_mut().expect("engaged drag");
        let y = position.y - self.repo_list.scroll.offset().y;
        if let Some(source) = order.iter().position(|id| id == &drag.repo)
            && let Some(target) = reorder_destination(source, order.len(), y, |i| {
                self.repo_list
                    .scroll
                    .bounds_for_item(i)
                    .map(|bounds| bounds.top() + bounds.size.height / 2.)
            })
        {
            let repo = order.remove(source);
            order.insert(target, repo);
        }
        self.repo_list.drag = Some(drag);
        cx.notify();
    }

    fn drop_repo(&mut self, drag: RepoDrag, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(order) = drag.order
            && let Some((entry, _)) = self.listed_repo(&drag.workspace, &drag.repo)
            && !entry.repos.iter().map(|repo| &repo.id).eq(order.iter())
        {
            self.save_repo_order(drag.workspace, order, window, cx);
        }
        cx.notify();
    }

    pub(super) fn repository_list(&self, cx: &Context<Self>) -> Div {
        let mut rows = gpui_kit::base::Tabs::new("sidebar-repositories")
            .axis(Axis::Vertical)
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(122.))
            .overflow_y_scroll()
            .track_scroll(&self.repo_list.scroll);
        if let Some(ws) = self
            .workspace
            .filter(|_| self.opening.is_none())
            .map(|i| &self.catalog.workspaces[i])
        {
            for i in self.repo_list.display_indices(ws) {
                let repo = &ws.repos[i];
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
                rows = rows.child(
                    gpui_kit::base::Tab::new(SharedString::from(format!("repo-{}", repo.id)))
                        .selected(self.active == Some(i))
                        .accessibility_label(label)
                        .flex_none()
                        .px_2()
                        .h(px(28.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(transparent_black())
                        .hover(|d| d.bg(rgb(crate::palette::row_hover())))
                        .when(self.active == Some(i), |d| {
                            d.bg(rgb(crate::palette::panel()))
                                .border_color(rgb(crate::palette::border_default()))
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .when(missing, |d| d.opacity(0.6))
                        .when(
                            self.repo_list
                                .drag
                                .as_ref()
                                .is_some_and(|drag| drag.order.is_some() && drag.repo == repo.id),
                            |tab| tab.cursor_grabbing().opacity(0.5),
                        )
                        .child(div().flex_none().child(icon("folder-git-2", 14.)))
                        .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
                        .tooltip(move |w, cx| Tooltip::new(tooltip.clone()).build(w, cx))
                        // Kit moves focus in the enclosing list. The reference also
                        // activates an available repository when the arrow key lands.
                        .on_key_down(cx.listener(move |view, event: &KeyDownEvent, _, cx| {
                            if event.keystroke.modifiers.modified() {
                                return;
                            }
                            let Some((workspace, i)) = view.listed_repo(&keyboard.0, &keyboard.1)
                            else {
                                return;
                            };
                            let visible = view.repo_list.display_indices(workspace);
                            let Some(i) = visible.iter().position(|&index| index == i) else {
                                return;
                            };
                            let count = visible.len();
                            let next = match event.keystroke.key.as_str() {
                                "down" => (i + 1) % count,
                                "up" => i.checked_sub(1).unwrap_or(count - 1),
                                "home" => 0,
                                "end" => count - 1,
                                _ => return,
                            };
                            view.repo_list.scroll.scroll_to_item(next);
                            cx.notify();
                            view.select_repo(visible[next], cx);
                        }))
                        .when(self.catalog.editable, |tab| {
                            tab.on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                                    if window.has_active_dialog(cx)
                                        || view.listed_repo(&menu.0, &menu.1).is_none()
                                    {
                                        return;
                                    }
                                    view.close_workspace_menu(window, cx);
                                    if let Some(active) = view.active_repo().cloned() {
                                        active.update(cx, |view, cx| view.clear_history_menu(cx));
                                    }
                                    let restore_focus = window.focused(cx);
                                    view.repo_list.menu = Some(RepoMenu {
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
                            if let Some((_, index)) = view.listed_repo(&click.0, &click.1) {
                                view.select_repo(index, cx);
                            }
                        })),
                );
            }
        }
        let entity = cx.weak_entity();
        let drag_view = cx.weak_entity();
        let drag = canvas(
            |bounds, w, _| w.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, w, _| {
                let press = drag_view.clone();
                let press_hitbox = hitbox.clone();
                w.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase.capture()
                        && event.button == MouseButton::Left
                        && press_hitbox.is_hovered_at(event.position, window)
                        && !window.has_active_dialog(cx)
                    {
                        _ = press.update(cx, |view, _| view.press_repo(event.position));
                    }
                });
                let movement = drag_view.clone();
                w.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if !phase.capture() {
                        return;
                    }
                    _ = movement.update(cx, |view, cx| {
                        if view.repo_list.drag.is_none() {
                            return;
                        }
                        if event.pressed_button == Some(MouseButton::Left) {
                            if window.has_active_dialog(cx) || !window.is_window_active() {
                                if view.repo_list.cancel_drag() {
                                    cx.notify();
                                }
                            } else if view
                                .repo_list
                                .drag
                                .as_ref()
                                .is_some_and(|drag| !drag.cancelled)
                            {
                                view.drag_repo(event.position, cx);
                            }
                        } else {
                            view.repo_list.drag = None;
                            cx.notify();
                        }
                    });
                });
                let release = drag_view.clone();
                w.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if !phase.capture() || event.button != MouseButton::Left {
                        return;
                    }
                    _ = release.update(cx, |view, cx| {
                        if let Some(drag) = view.repo_list.drag.take()
                            && (drag.cancelled || drag.order.is_some())
                        {
                            if !drag.cancelled
                                && !window.has_active_dialog(cx)
                                && window.is_window_active()
                            {
                                view.drop_repo(drag, window, cx);
                            } else {
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }
                    });
                });
            },
        )
        .absolute()
        .inset_0();
        div()
            .relative()
            .flex_none()
            .child(rows)
            .child(drag)
            .capture_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && view.repo_list.cancel_drag() {
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_children_prepainted(move |_, w, cx| {
                let entity = entity.clone();
                w.defer(cx, move |_, cx| {
                    _ = entity.update(cx, |view, cx| {
                        if view.opening.is_none()
                            && let Some(id) = view.repo_list.reveal_repo.take()
                            && let Some(index) = view.active
                            && let Some(workspace) = view.workspace
                            && view.catalog.workspaces[workspace].repos[index].id == id
                            && let Some(visible) = view
                                .repo_list
                                .visible_index(&view.catalog.workspaces[workspace], index)
                        {
                            view.repo_list.scroll.scroll_to_item(visible);
                            cx.notify();
                        }
                    });
                });
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{px, reorder_destination};

    #[test]
    fn a_drag_only_reorders_after_crossing_another_row_center() {
        let row_center = |i| [px(15.), px(45.), px(75.), px(105.)].get(i).copied();
        assert_eq!(reorder_destination(0, 4, px(27.), row_center), None);
        assert_eq!(reorder_destination(0, 4, px(44.), row_center), None);
        assert_eq!(reorder_destination(0, 4, px(46.), row_center), Some(1));
        assert_eq!(reorder_destination(2, 4, px(28.), row_center), Some(1));
        assert_eq!(reorder_destination(3, 4, px(10.), row_center), Some(0));
    }
}
