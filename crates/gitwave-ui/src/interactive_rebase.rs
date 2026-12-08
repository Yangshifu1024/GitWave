use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use gitwave_core::{
    application::desktop_services::{
        InteractiveRebaseAction as Action, InteractiveRebaseKind, InteractiveRebaseResult,
        InteractiveRebaseTodo, autosquash_todos,
    },
    application::{
        AppContext,
        branch_checkout::rebase::{
            InteractiveRebasePlan, prepare_fixup_autosquash, prepare_interactive_rebase,
        },
    },
    domain::workspace::RepoRef,
};
use nsh_base::{SelectItem, SelectValue};
use nsh_core::{TouchEvent, TouchPhase, keymap::Keystroke, prelude::*};

const ACTIONS: [(&str, &str, Action); 6] = [
    ("pick", "Pick", Action::Pick),
    ("reword", "Reword", Action::Reword),
    ("edit", "Edit", Action::Edit),
    ("squash", "Squash", Action::Squash),
    ("fixup", "Fixup", Action::Fixup),
    ("drop", "Drop", Action::Drop),
];

#[derive(Clone, Copy)]
pub(crate) struct InteractiveRebase {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repo: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    change_count: Memo<Option<usize>>,
    session: Signal<Option<Session>>,
    commits: Signal<Vec<InteractiveRebaseTodo>>,
    autosquash: Signal<bool>,
    error: Signal<Option<SharedString>>,
}

#[derive(Clone)]
enum SessionTitle {
    Branch(String),
    ApplyFixups,
}

#[derive(Clone)]
struct Session {
    repo: RepoRef,
    title: SessionTitle,
    original_todos: Vec<InteractiveRebaseTodo>,
    plan: Arc<InteractiveRebasePlan>,
}

pub(crate) fn result_message(result: InteractiveRebaseResult) -> String {
    match result.kind {
        InteractiveRebaseKind::Clean | InteractiveRebaseKind::AlreadyUpToDate => {
            nsh_core::t!("branches.irebase.completed")
        }
        InteractiveRebaseKind::PausedForEdit => {
            nsh_core::t!("branches.irebase.pausedInChanges")
        }
        InteractiveRebaseKind::Conflicts | InteractiveRebaseKind::AutoAborted => {
            nsh_core::t!(
                "branches.irebase.stopped",
                files = result.conflicts.join(", ")
            )
        }
    }
}

impl InteractiveRebase {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repo: Signal<Option<RepoRef>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
        change_count: Memo<Option<usize>>,
    ) -> Self {
        let state = Self {
            owner: Owner::current(),
            context,
            repo,
            busy,
            notice,
            change_count,
            session: signal_with(None, SignalEquals::Never),
            commits: signal_with(Vec::new(), SignalEquals::Never),
            autosquash: signal(false),
            error: signal(None),
        };
        effect(move || {
            let _ = repo.get();
            state.session.set(None);
            state.autosquash.set(false);
        });
        state
    }

    pub(crate) fn open(self, upstream: String) {
        let Some((repo, context)) = self.repo.get_untracked().zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        let captured = repo.clone();
        let branch = upstream.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                prepare_interactive_rebase(&context, &captured.workspace_id, &captured.id, &branch)
            })
            .await;
            self.finish_open(repo, SessionTitle::Branch(upstream), result);
        });
    }

    pub(crate) fn open_apply_fixups(self) {
        let Some((repo, context)) = self.repo.get_untracked().zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        let captured = repo.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                prepare_fixup_autosquash(&context, &captured.workspace_id, &captured.id)
            })
            .await;
            self.finish_open(repo, SessionTitle::ApplyFixups, result);
        });
    }

    fn finish_open<E: std::fmt::Display>(
        self,
        repo: RepoRef,
        title: SessionTitle,
        result: std::result::Result<gitwave_core::domain::error::Result<InteractiveRebasePlan>, E>,
    ) {
        self.busy.set(false);
        if !self.is_current(&repo) {
            return;
        }
        match result {
            Ok(Ok(plan)) if plan.todos().is_empty() => {
                self.notice
                    .set(nsh_core::t!("branches.irebase.noLocalCommits").into());
            }
            Ok(Ok(plan)) => {
                let original_todos = plan.todos().to_vec();
                let enabled = plan.autosquash_default();
                let initial = if enabled {
                    autosquash_todos(&original_todos)
                } else {
                    original_todos.clone()
                };
                self.autosquash.set(enabled);
                self.commits.set(initial);
                self.error.set(None);
                self.session.set(Some(Session {
                    repo,
                    title,
                    original_todos,
                    plan: Arc::new(plan),
                }));
            }
            Ok(Err(error)) => self.notice.set(crate::locale::error_message(&error).into()),
            Err(error) => self.notice.set(error.to_string().into()),
        }
    }

    pub(crate) fn dialog(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        dynamic(move || {
            self.session
                .get()
                .map(|session| self.editor(session, on_change.clone()))
        })
    }

    fn editor(self, session: Session, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let title_kind = session.title.clone();
        let title = move || match &title_kind {
            SessionTitle::Branch(name) => nsh_core::t!("branches.irebase.title", name = name),
            SessionTitle::ApplyFixups => nsh_core::t!("branches.irebase.applyFixupsTitle"),
        };
        let original_for_toggle = session.original_todos.clone();
        let original_for_warning = session.original_todos.clone();
        let pushed_oids = session.plan.pushed_oids().clone();
        let fast_forwardable_prefix = session.plan.fast_forwardable_prefix();
        let rewrites_pushed = computed(move || {
            if pushed_oids.is_empty() {
                return false;
            }
            self.commits.with(|current| {
                rewrites_pushed_commit(
                    &original_for_warning,
                    current,
                    &pushed_oids,
                    fast_forwardable_prefix,
                )
            })
        });
        let close = move || self.close();
        let drag = signal(None::<(String, f32)>);
        let drop_target = signal(None::<String>);
        let clear_drag = move || {
            drag.set(None);
            drop_target.set(None);
        };
        crate::ui::dialog()
            .label(title.clone())
            .on_cancel(close)
            .child(crate::ui::dialog_body_with_backdrop(
                view()
                    .p_4()
                    .gap_3()
                    .child(crate::ui::dialog_heading(title, close))
                    .child(crate::ui::dialog_label(|| {
                        nsh_core::t!("branches.irebase.hint")
                    }))
                    .child(
                        crate::ui::checkbox(
                            || nsh_core::t!("branches.irebase.autosquash"),
                            move || self.autosquash.get(),
                            move |checked| {
                                if self.busy.get_untracked() {
                                    return;
                                }
                                self.autosquash.set(checked);
                                let next = self.commits.with_untracked(|current| {
                                    apply_autosquash_toggle(&original_for_toggle, current, checked)
                                });
                                self.commits.set(next);
                            },
                        )
                        .disabled(self.busy),
                    )
                    .child(dynamic(move || {
                        rewrites_pushed.get().then(|| {
                            view()
                                .px_3()
                                .py_2()
                                .app_class("rounded-md border border-amber-500/40 bg-amber-500/10")
                                .child(
                                    text(|| nsh_core::t!("branches.irebase.pushedWarning"))
                                        .app_class(
                                            "text-[12px] text-amber-700 dark:text-amber-400",
                                        ),
                                )
                        })
                    }))
                    .child(dynamic(move || {
                        let message = match self.change_count.get() {
                            Some(0) => return None,
                            Some(1) => nsh_core::t!("branches.irebase.dirtyWarning_one", count = 1),
                            Some(count) => {
                                nsh_core::t!("branches.irebase.dirtyWarning_other", count = count)
                            }
                            None => nsh_core::t!("branches.irebase.worktreeStatusError"),
                        };
                        Some(text(message).app_class("text-[12px] text-destructive"))
                    }))
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(
                        scroll()
                            .max_h(move || px(nsh_core::element::window().height.0 * 0.48))
                            .app_class("rounded-md border border-border")
                            .on_mouse_leave(move |_: &MouseEvent| clear_drag())
                            .on_mouse_up(move |event: &MouseEvent| {
                                if event.button == Some(MouseButton::Left) {
                                    clear_drag();
                                }
                            })
                            .child(view().p_1().gap_1().child(each(
                                move || {
                                    self.commits.with(|commits| {
                                        commits
                                            .iter()
                                            .map(|todo| todo.oid.clone())
                                            .collect::<Vec<_>>()
                                    })
                                },
                                String::clone,
                                move |oid, index| {
                                    self.todo_row(oid.get(), index, drag, drop_target)
                                },
                            ))),
                    )
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_cancel()
                                    .disabled(self.busy)
                                    .on_press(close),
                            )
                            .child(
                                crate::ui::dialog_primary()
                                    .child(text(|| nsh_core::t!("branches.irebase.start")))
                                    .disabled(move || {
                                        self.busy.get() || self.change_count.get() != Some(0)
                                    })
                                    .on_press(move || self.start(on_change.clone())),
                            ),
                    ),
                672.0,
                true,
                close,
            ))
    }

    fn todo_row(
        self,
        oid: String,
        index: nsh_core::element::ReadSignal<usize>,
        drag: Signal<Option<(String, f32)>>,
        drop_target: Signal<Option<String>>,
    ) -> impl IntoElement {
        let sha = oid.chars().take(7).collect::<String>();
        let summary = self.commits.with_untracked(|commits| {
            commits
                .iter()
                .find(|todo| todo.oid == oid)
                .map(|todo| todo.summary.clone())
                .unwrap_or_default()
        });
        let action = computed({
            let oid = oid.clone();
            move || {
                self.commits.with(|commits| {
                    commits
                        .iter()
                        .find(|todo| todo.oid == oid)
                        .map_or(Action::Pick, |todo| todo.action)
                })
            }
        });
        let capture = KeyCapture::keys(
            ["alt+up", "alt+down"]
                .into_iter()
                .map(|key| Keystroke::parse(key, os()).expect("rebase order key")),
        );
        let moved = oid.clone();
        let target = oid.clone();
        let released_on = oid.clone();
        let drag_source = oid.clone();
        let highlighted = oid.clone();
        let edited = oid.clone();
        view()
            .gap_1()
            .px_2()
            .py_1()
            .app_class(move || Some(if drop_target.with(|target| target.as_deref() == Some(&highlighted)) {
                "rounded-md border border-ring bg-row-selection"
            } else {
                "rounded-md border border-border bg-secondary"
            }.into()))
            .on_mouse_move(move |event: &MouseEvent| {
                if event.pressed_button == Some(MouseButton::Left)
                    && drag.with_untracked(|from| from.as_ref().is_some_and(|(_, start)| {
                        (event.page_position.y.0 - start).abs() >= 5.0
                    }))
                {
                    drop_target.set(Some(target.clone()));
                }
            })
            .on_mouse_leave(move |_: &MouseEvent| drop_target.set(None))
            .on_mouse_up(move |event: &MouseEvent| {
                if event.button == Some(MouseButton::Left)
                    && !self.busy.get_untracked()
                    && let Some((from, start)) = drag.get_untracked()
                    && (event.page_position.y.0 - start).abs() >= 5.0
                {
                    self.reorder(&from, &released_on);
                }
            })
            .child(view().flex_row().items_center().gap_2()
                .child(
                    view().focusable(true)
                        .label(|| nsh_core::t!("conflicts.reorderHint"))
                        .app_class("h-6 w-4 flex-none items-center justify-center rounded-sm text-muted-foreground focus-visible:border-ring")
                        .cursor(Cursor::Grab)
                        .capture_keys(capture)
                        .on_key_down(move |event: &KeyEvent| {
                            if event.default_prevented && event.modifiers.alt {
                                let old = index.get_untracked();
                                if let Some(next) = match event.key.as_ref() {
                                    "ArrowUp" => old.checked_sub(1),
                                    "ArrowDown" => old.checked_add(1),
                                    _ => None,
                                } {
                                    self.move_to(&moved, next);
                                }
                            }
                        })
                        .on_touch(move |event: &TouchEvent| {
                            if event.phase == TouchPhase::Start
                                && !self.busy.get_untracked()
                                && let Some(point) = event.points.first().filter(|point| {
                                    point.changed && point.pointer_type == PointerType::Mouse
                                })
                            {
                                drag.set(Some((drag_source.clone(), point.page.y.0)));
                            }
                        })
                        .child(
                            crate::chrome::icon(crate::chrome::glyph::DOTS_SIX_VERTICAL, 14.0)
                                .pointer_events(PointerEvents::None),
                        ),
                )
                .child(
                    crate::ui::select(
                        || nsh_core::t!("branches.irebase.actionAria"),
                        move || Some(action_label(action.get()).into()),
                    )
                    .items(ACTIONS.iter().map(|(id, label, _)| SelectItem::new(*id, *label)).collect::<Vec<_>>())
                    .value(move || SelectValue::from(Some(SharedString::from(action_id(action.get())))))
                    .w(px(90.0))
                    .h(px(24.0))
                    .flex_none()
                    .disabled(self.busy)
                    .on_change(move |value: &Option<SharedString>| {
                        if let Some((_, _, action)) = ACTIONS.iter().find(|(id, _, _)| Some(*id) == value.as_deref()) {
                            self.edit_todo(&edited, |todo| todo.action = *action);
                        }
                    }),
                )
                .child(text(sha).app_class("shrink-0 font-mono text-[11px] text-muted-foreground"))
                .child(text(summary).app_class("min-w-0 flex-1 truncate text-xs"))
                .children([(-1_isize, "branches.irebase.moveEarlier", crate::chrome::glyph::ARROW_UP), (1, "branches.irebase.moveLater", crate::chrome::glyph::ARROW_DOWN)].map(|(direction, label, icon)| {
                    let moved = oid.clone();
                    crate::ui::dialog_secondary()
                        .h(px(24.0))
                        .w(px(24.0))
                        .px(px(0.0))
                        .accessibility_label(move || Some(nsh_core::t!(label).into()))
                        .child(crate::chrome::icon(icon, 12.0))
                        .disabled(move || self.busy.get() || index.get().checked_add_signed(direction).is_none_or(|i| i >= self.commits.with(Vec::len)))
                        .on_press(move || {
                            if let Some(next) = index.get_untracked().checked_add_signed(direction) {
                                self.move_to(&moved, next);
                            }
                        })
                })),
            )
            .child(dynamic(move || {
                let label = match action.get() {
                    Action::Reword => "branches.irebase.rewordPlaceholder",
                    Action::Squash => "branches.irebase.squashPlaceholder",
                    _ => return None,
                };
                let message = oid.clone();
                let edited = oid.clone();
                let composing = signal(false);
                Some(crate::ui::dialog_input()
                    .label(move || nsh_core::t!(label))
                    .placeholder(move || nsh_core::t!(label))
                    .multiline(true)
                    .h(px(48.0))
                    .readonly(self.busy)
                    .on_composition_change(move |event: &Composition| composing.set(event.composing))
                    .on_key_press(move |key: &str| {
                        if key == "Escape" && !composing.get_untracked() {
                            self.close();
                        }
                    })
                    .value(move || self.commits.with(|commits| {
                        commits.iter().find(|todo| todo.oid == message).and_then(|todo| todo.message.clone()).unwrap_or_default()
                    }))
                    .on_change(move |value: &str| {
                        self.edit_todo(&edited, |todo| todo.message = (!value.trim().is_empty()).then(|| value.to_owned()));
                    }))
            }))
    }

    fn edit_todo(self, oid: &str, edit: impl FnOnce(&mut InteractiveRebaseTodo)) {
        if !self.busy.get_untracked() {
            self.commits.update(|commits| {
                if let Some(todo) = commits.iter_mut().find(|todo| todo.oid == oid) {
                    edit(todo);
                }
            });
        }
    }

    fn reorder(self, from: &str, to: &str) {
        let target = self
            .commits
            .with_untracked(|commits| commits.iter().position(|todo| todo.oid == to));
        if let Some(target) = target {
            self.move_to(from, target);
        }
    }

    fn move_to(self, oid: &str, next: usize) {
        if self.busy.get_untracked() {
            return;
        }
        self.commits.update(|commits| {
            if let Some(index) = commits.iter().position(|todo| todo.oid == oid)
                && next != index
                && next < commits.len()
            {
                let item = commits.remove(index);
                commits.insert(next, item);
            }
        });
    }

    fn start(self, on_change: impl Fn() + 'static) {
        let Some((session, context)) = self
            .session
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked()
            || !self.is_current(&session.repo)
            || self.change_count.get_untracked() != Some(0)
        {
            return;
        }
        let mut commits = self.commits.get_untracked();
        if commits
            .iter()
            .any(|todo| todo.action == Action::Reword && todo.message.is_none())
        {
            self.error.set(Some(
                "Enter a new message for each commit marked Reword".into(),
            ));
            return;
        }
        // Strip preserved draft messages from actions that do not accept a
        // custom commit message so only Reword / Squash send edited text.
        for todo in &mut commits {
            if !matches!(todo.action, Action::Reword | Action::Squash) {
                todo.message = None;
            }
        }
        self.error.set(None);
        self.busy.set(true);
        let plan = session.plan.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || plan.execute(&context, &commits)).await;
            self.busy.set(false);
            if !self.is_current(&session.repo) {
                return;
            }
            match result {
                Ok(Ok(result)) => {
                    self.session.set(None);
                    self.notice.set(result_message(result).into());
                    on_change();
                }
                Ok(Err(error)) => self
                    .error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn close(self) {
        if !self.busy.get_untracked() {
            self.session.set(None);
        }
    }

    fn is_current(self, repo: &RepoRef) -> bool {
        self.repo
            .with_untracked(|selected| selected.as_ref() == Some(repo))
    }
}

fn action_id(action: Action) -> &'static str {
    ACTIONS
        .iter()
        .find(|(_, _, value)| *value == action)
        .map_or("pick", |(id, _, _)| id)
}

fn action_label(action: Action) -> &'static str {
    ACTIONS
        .iter()
        .find(|(_, _, value)| *value == action)
        .map_or("Pick", |(_, label, _)| label)
}

/// Recompute the todo list after toggling Autosquash while preserving any
/// custom commit messages (and `Reword` actions on non-autosquashed rows)
/// that the user already edited in the dialog.
fn apply_autosquash_toggle(
    original: &[InteractiveRebaseTodo],
    current: &[InteractiveRebaseTodo],
    checked: bool,
) -> Vec<InteractiveRebaseTodo> {
    let preserved: HashMap<&str, (Action, Option<String>)> = current
        .iter()
        .filter(|todo| todo.message.is_some())
        .map(|todo| (todo.oid.as_str(), (todo.action, todo.message.clone())))
        .collect();
    let mut next = if checked {
        autosquash_todos(original)
    } else {
        original.to_vec()
    };
    for todo in &mut next {
        if let Some((prev_action, message)) = preserved.get(todo.oid.as_str()) {
            todo.message = message.clone();
            if todo.action == Action::Pick && *prev_action == Action::Reword {
                todo.action = Action::Reword;
            }
        }
    }
    next
}

/// Returns `true` if applying `current` instead of `original` would rewrite any
/// commit already reachable from a remote-tracking branch.
///
/// `fast_forwardable_prefix` is the number of leading entries in `original`
/// that form a single-parent linear chain anchored directly on the rebase base
/// and can therefore be fast-forwarded by `replay_sequence` without rewriting
/// their OIDs.
fn rewrites_pushed_commit(
    original: &[InteractiveRebaseTodo],
    current: &[InteractiveRebaseTodo],
    pushed_oids: &BTreeSet<String>,
    fast_forwardable_prefix: usize,
) -> bool {
    if pushed_oids.is_empty() {
        return false;
    }
    let prefix_limit = fast_forwardable_prefix
        .min(original.len())
        .min(current.len());
    let mut unchanged_prefix = 0usize;
    while unchanged_prefix < prefix_limit {
        let orig = &original[unchanged_prefix];
        let cur = &current[unchanged_prefix];
        let absorbed_by_next = current[unchanged_prefix + 1..]
            .iter()
            .find(|next| next.action != Action::Drop)
            .is_some_and(|next| matches!(next.action, Action::Fixup | Action::Squash));
        if orig.oid == cur.oid && cur.action == Action::Pick && !absorbed_by_next {
            unchanged_prefix += 1;
        } else {
            break;
        }
    }
    original[unchanged_prefix..]
        .iter()
        .any(|todo| pushed_oids.contains(&todo.oid))
        || current[unchanged_prefix..]
            .iter()
            .any(|todo| pushed_oids.contains(&todo.oid))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn todo(oid: &str, summary: &str, action: Action) -> InteractiveRebaseTodo {
        InteractiveRebaseTodo {
            oid: oid.to_owned(),
            summary: summary.to_owned(),
            action,
            message: None,
        }
    }

    #[test]
    fn rewrites_pushed_commit_detects_fixup_onto_pushed_target() {
        let original = vec![
            todo("aaa1111", "feat: login", Action::Pick),
            todo("bbb2222", "feat: profile", Action::Pick),
            todo("ccc3333", "fixup! feat: login", Action::Pick),
        ];
        let pushed = BTreeSet::from(["aaa1111".to_owned()]);
        assert!(!rewrites_pushed_commit(&original, &original, &pushed, 3));
        let squashed = autosquash_todos(&original);
        assert!(rewrites_pushed_commit(&original, &squashed, &pushed, 3));
    }

    #[test]
    fn rewrites_pushed_commit_ignores_local_fixup_after_pushed_prefix() {
        let original = vec![
            todo("aaa1111", "feat: pushed", Action::Pick),
            todo("bbb2222", "feat: local", Action::Pick),
            todo("ccc3333", "fixup! feat: local", Action::Pick),
        ];
        let pushed = BTreeSet::from(["aaa1111".to_owned()]);
        let squashed = autosquash_todos(&original);
        assert!(!rewrites_pushed_commit(&original, &squashed, &pushed, 3));
    }

    #[test]
    fn rewrites_pushed_commit_detects_fixup_across_dropped_commit() {
        let original = vec![
            todo("aaa1111", "feat: pushed", Action::Pick),
            todo("bbb2222", "chore: temp", Action::Pick),
            todo("ccc3333", "fixup! feat: pushed", Action::Pick),
        ];
        let current = vec![
            todo("aaa1111", "feat: pushed", Action::Pick),
            todo("bbb2222", "chore: temp", Action::Drop),
            todo("ccc3333", "fixup! feat: pushed", Action::Fixup),
        ];
        let pushed = BTreeSet::from(["aaa1111".to_owned()]);
        assert!(rewrites_pushed_commit(&original, &current, &pushed, 3));
    }

    #[test]
    fn rewrites_pushed_commit_warns_when_prefix_not_fast_forwardable() {
        let original = vec![
            todo("aaa1111", "feat: pushed", Action::Pick),
            todo("bbb2222", "merge: pushed merge", Action::Pick),
        ];
        let pushed_first = BTreeSet::from(["aaa1111".to_owned()]);
        // Diverged base: fast_forwardable_prefix == 0 -> even first commit is rewritten.
        assert!(rewrites_pushed_commit(
            &original,
            &original,
            &pushed_first,
            0
        ));
        // Only first commit is fast-forwardable; second (merge) will be rewritten.
        let pushed_second = BTreeSet::from(["bbb2222".to_owned()]);
        assert!(rewrites_pushed_commit(
            &original,
            &original,
            &pushed_second,
            1
        ));
    }

    #[test]
    fn apply_autosquash_toggle_preserves_edited_reword_and_squash_messages() {
        let original = vec![
            todo("aaa1111", "feat: login", Action::Pick),
            todo("bbb2222", "squash! feat: login", Action::Pick),
        ];
        let mut edited = autosquash_todos(&original);
        edited[0].action = Action::Reword;
        edited[0].message = Some("feat: login (edited)".into());
        edited[1].message = Some("combined squash note".into());

        let untoggled = apply_autosquash_toggle(&original, &edited, false);
        assert_eq!(untoggled[0].action, Action::Reword);
        assert_eq!(
            untoggled[0].message.as_deref(),
            Some("feat: login (edited)")
        );
        assert_eq!(untoggled[1].action, Action::Pick);
        assert_eq!(
            untoggled[1].message.as_deref(),
            Some("combined squash note")
        );

        let retoggled = apply_autosquash_toggle(&original, &untoggled, true);
        assert_eq!(retoggled[0].action, Action::Reword);
        assert_eq!(
            retoggled[0].message.as_deref(),
            Some("feat: login (edited)")
        );
        assert_eq!(retoggled[1].action, Action::Squash);
        assert_eq!(
            retoggled[1].message.as_deref(),
            Some("combined squash note")
        );
    }
}
