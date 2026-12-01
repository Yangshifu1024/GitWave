//! Recovery timeline for HEAD or the current branch.
use crate::{history_time, locale, native_runtime, status, ui};
use gitwave_core::{
    application::use_cases::{
        create_branch_in_repo, explain_reflog, list_reflog_in_repo, reset_hard_in_repo,
    },
    infrastructure::git::reflog::ReflogEntry,
};
use gpui_kit::{
    component::{
        WindowExt,
        input::{Input, InputEvent, InputState},
    },
    prelude::*,
    *,
};

#[derive(Clone, PartialEq, Eq)]
struct EntryKey {
    time: i64,
    new_oid: String,
    message: String,
}

pub(crate) fn recovers_old(action: &str) -> bool {
    matches!(action, "reset" | "amend")
}

pub(crate) fn recovery_oid<'a>(action: &str, old_oid: &'a str, new_oid: &'a str) -> &'a str {
    if recovers_old(action) {
        old_oid
    } else {
        new_oid
    }
}

pub(crate) fn reflog_reference(branch_scope: bool, branch: Option<&str>) -> String {
    match branch.filter(|_| branch_scope) {
        Some(name) => name.to_owned(),
        None => "HEAD".to_owned(),
    }
}

pub(crate) fn recovery_branch_name(oid: &str) -> String {
    format!("recovery-{}", oid.chars().take(7).collect::<String>())
}

pub(crate) fn branch_name_ready(name: &str) -> bool {
    !name.trim().is_empty()
}

fn entry_key(entry: &ReflogEntry) -> EntryKey {
    EntryKey {
        time: entry.time,
        new_oid: entry.new_oid.clone(),
        message: entry.message.clone(),
    }
}

fn short_oid(oid: &str) -> String {
    oid.chars().take(7).collect()
}

enum Recovery {
    Branch {
        oid: String,
        recovers_old: bool,
        name: Entity<InputState>,
    },
    Reset {
        oid: String,
        branch: String,
    },
}

struct RecoveryPrompt {
    kind: Recovery,
    dismissed: bool,
    closing: bool,
    panel: WeakEntity<Panel>,
}

pub struct Panel {
    target: crate::history::Repository,
    owner: WeakEntity<crate::repository::RepoView>,
    entries: Vec<ReflogEntry>,
    reference: String,
    branch_scope: bool,
    expanded: bool,
    loaded: bool,
    loading: bool,
    load_error: Option<String>,
    selected: Option<EntryKey>,
    busy: bool,
    ai_busy: bool,
    ai_text: Option<String>,
    ai_generation: u64,
    prompt: Option<Entity<RecoveryPrompt>>,
    dialog_open: bool,
    generation: u64,
    active: bool,
    // A refresh is already waiting to read the branch outside this update.
    refresh_queued: bool,
}

impl Panel {
    pub fn new(
        target: crate::history::Repository,
        owner: WeakEntity<crate::repository::RepoView>,
    ) -> Self {
        Self {
            target,
            owner,
            entries: Vec::new(),
            reference: "HEAD".to_owned(),
            branch_scope: false,
            expanded: false,
            loaded: false,
            loading: false,
            load_error: None,
            selected: None,
            busy: false,
            ai_busy: false,
            ai_text: None,
            ai_generation: 0,
            prompt: None,
            dialog_open: false,
            generation: 0,
            active: false,
            refresh_queued: false,
        }
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.active = true;
        self.refresh(cx);
    }

    pub fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.active = false;
        self.generation += 1;
        self.ai_generation += 1;
        self.loading = false;
        if self.dialog_open {
            self.dialog_open = false;
            if let Some(prompt) = &self.prompt {
                prompt.update(cx, |prompt, cx| {
                    prompt.dismissed = true;
                    cx.notify();
                });
            }
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.active || self.refresh_queued {
            return;
        }
        // Callers run inside the repository update, so the branch is read
        // after that update ends. The list is queried only with that result.
        self.refresh_queued = true;
        let owner = self.owner.clone();
        let panel = cx.entity().downgrade();
        cx.defer(move |cx| {
            let branch = owner
                .upgrade()
                .and_then(|owner| owner.read(cx).checkout_branch());
            _ = panel.update(cx, |panel, cx| {
                panel.refresh_queued = false;
                if !panel.active {
                    return;
                }
                let reference = reflog_reference(panel.branch_scope, branch.as_deref());
                if panel.reference != reference {
                    panel.reference = reference;
                    panel.selected = None;
                    panel.ai_text = None;
                }
                panel.begin_load(cx);
            });
        });
    }

    fn begin_load(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let reference = self.reference.clone();
        self.loading = true;
        let target = self.target.clone();
        let task = cx.background_executor().spawn(async move {
            list_reflog_in_repo(&target.core, &target.workspace, &target.repo, &reference)
                .map_err(|error| locale::app_error(&error))
        });
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                if panel.generation != generation {
                    return;
                }
                panel.loading = false;
                match result {
                    Ok(entries) => {
                        panel.entries = entries;
                        panel.loaded = true;
                        panel.load_error = None;
                        if panel.selected.as_ref().is_some_and(|key| {
                            !panel.entries.iter().any(|entry| &entry_key(entry) == key)
                        }) {
                            panel.selected = None;
                            panel.ai_text = None;
                        }
                    }
                    Err(error) => panel.load_error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_scope(&mut self, branch_scope: bool, cx: &mut Context<Self>) {
        if self.branch_scope == branch_scope {
            return;
        }
        self.branch_scope = branch_scope;
        self.selected = None;
        self.ai_text = None;
        self.refresh(cx);
    }

    fn toggle(&mut self, key: EntryKey, cx: &mut Context<Self>) {
        if self.selected.as_ref() == Some(&key) {
            self.selected = None;
        } else {
            self.selected = Some(key);
        }
        self.ai_text = None;
        cx.notify();
    }

    fn selected_entry(&self) -> Option<&ReflogEntry> {
        let key = self.selected.as_ref()?;
        self.entries.iter().find(|entry| &entry_key(entry) == key)
    }

    fn open_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        if self.busy || self.dialog_open || window.has_active_dialog(cx) {
            return;
        }
        let oid = recovery_oid(&entry.action, &entry.old_oid, &entry.new_oid).to_owned();
        let recovers_old = recovers_old(&entry.action);
        let default_name = recovery_branch_name(&oid);
        let name = cx.new(|cx| InputState::new(window, cx));
        name.update(cx, |input, cx| input.set_value(default_name, window, cx));
        cx.subscribe(&name, |_: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.open_prompt(
            Recovery::Branch {
                oid,
                recovers_old,
                name,
            },
            window,
            cx,
        );
    }

    fn open_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        if self.busy || self.dialog_open || window.has_active_dialog(cx) {
            return;
        }
        let oid = recovery_oid(&entry.action, &entry.old_oid, &entry.new_oid).to_owned();
        let branch = self
            .owner
            .upgrade()
            .and_then(|owner| owner.read(cx).checkout_branch())
            .unwrap_or_else(|| locale::reflog("currentBranch").to_owned());
        self.open_prompt(Recovery::Reset { oid, branch }, window, cx);
    }

    fn open_prompt(&mut self, kind: Recovery, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.weak_entity();
        let prompt = cx.new(|_| RecoveryPrompt {
            kind,
            dismissed: false,
            closing: false,
            panel: panel.clone(),
        });
        self.prompt = Some(prompt.clone());
        self.dialog_open = true;
        let title = prompt_title(&prompt.read(cx).kind);
        let dismiss = panel.clone();
        ui::open_dialog(window, cx, move |dialog, _, _| {
            let dismiss = dismiss.clone();
            dialog
                .centered()
                .width(px(440.))
                .rounded(px(12.))
                .bg(rgb(crate::palette::elevated()))
                .border_color(rgb(crate::palette::border()))
                .title(title.clone())
                .on_cancel(move |_, _, cx| {
                    if let Some(panel) = dismiss.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.dialog_open = false;
                            cx.notify();
                        });
                    }
                    true
                })
                .child(prompt.clone())
        });
    }

    fn create_recovery_branch(&mut self, name: String, oid: String, cx: &mut Context<Self>) {
        if self.busy || !self.active || !branch_name_ready(&name) {
            return;
        }
        self.busy = true;
        self.dialog_open = false;
        cx.notify();
        let target = self.target.clone();
        let owner = self.owner.clone();
        let created = name.trim().to_owned();
        let task = cx.background_executor().spawn(async move {
            create_branch_in_repo(
                &target.core,
                &target.workspace,
                &target.repo,
                &created,
                &oid,
            )
            .map(|()| created)
            .map_err(|error| locale::app_error(&error))
        });
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                panel.busy = false;
                match result {
                    Ok(name) => {
                        let message =
                            locale::interpolate(locale::reflog("recoveryBranchCreated"), |key| {
                                (key == "name").then_some(name.as_str())
                            });
                        status::notice(message, true, cx);
                        let owner = owner.clone();
                        cx.defer(move |cx| refresh_owner(&owner, cx));
                    }
                    Err(error) => status::notice(error, false, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reset_to(&mut self, oid: String, cx: &mut Context<Self>) {
        if self.busy || !self.active {
            return;
        }
        self.busy = true;
        self.dialog_open = false;
        self.selected = None;
        self.ai_text = None;
        cx.notify();
        let target = self.target.clone();
        let owner = self.owner.clone();
        let task = cx.background_executor().spawn(async move {
            reset_hard_in_repo(&target.core, &target.workspace, &target.repo, &oid)
                .map(|()| short_oid(&oid))
                .map_err(|error| locale::app_error(&error))
        });
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                panel.busy = false;
                match result {
                    Ok(oid) => {
                        let message = locale::interpolate(locale::reflog("branchReset"), |key| {
                            (key == "oid").then_some(oid.as_str())
                        });
                        status::notice(message, true, cx);
                        let owner = owner.clone();
                        cx.defer(move |cx| refresh_owner(&owner, cx));
                    }
                    Err(error) => status::notice(error, false, cx),
                }
                panel.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn explain(&mut self, cx: &mut Context<Self>) {
        if self.ai_busy {
            return;
        }
        let Some(entry) = self.selected_entry().cloned() else {
            return;
        };
        let Ok(runtime) = native_runtime::runtime() else {
            status::notice(locale::reflog("aiExplain"), false, cx);
            return;
        };
        self.ai_busy = true;
        self.ai_text = None;
        self.ai_generation += 1;
        let generation = self.ai_generation;
        let key = self.selected.clone();
        let target = self.target.clone();
        let language = crate::preferences::ai_language();
        cx.notify();
        let response = runtime.spawn(async move {
            explain_reflog(
                &target.core,
                target.workspace,
                entry.old_oid,
                entry.new_oid,
                entry.action,
                entry.message,
                Some(language.to_owned()),
            )
            .await
            .map_err(|error| locale::app_error(&error))
        });
        cx.spawn(async move |panel, cx| {
            let result = response.await;
            _ = panel.update(cx, |panel, cx| {
                if panel.ai_generation != generation {
                    return;
                }
                panel.ai_busy = false;
                if panel.selected != key || !panel.active {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(Ok(text)) => panel.ai_text = Some(text),
                    Ok(Err(error)) => status::notice(error, false, cx),
                    Err(error) => status::notice(error.to_string(), false, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn refresh_owner(owner: &WeakEntity<crate::repository::RepoView>, cx: &mut App) {
    if let Some(owner) = owner.upgrade() {
        owner.update(cx, |view, cx| view.note_reflog_changed(cx));
    }
}

fn prompt_title(kind: &Recovery) -> String {
    match kind {
        Recovery::Branch { .. } => locale::reflog("createBranchTitle").to_owned(),
        Recovery::Reset { oid, branch } => {
            let short = short_oid(oid);
            locale::interpolate(locale::reflog("resetTitle"), |key| match key {
                "name" => Some(branch.as_str()),
                "oid" => Some(short.as_str()),
                _ => None,
            })
        }
    }
}

impl Render for RecoveryPrompt {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.dismissed && !self.closing {
            self.closing = true;
            cx.defer_in(window, |_, window, cx| {
                window.close_dialog(cx);
            });
        }
        let busy = self
            .panel
            .upgrade()
            .is_some_and(|panel| panel.read(cx).busy);
        let panel = self.panel.clone();
        match &self.kind {
            Recovery::Branch {
                oid,
                recovers_old,
                name,
            } => {
                let ready = branch_name_ready(&name.read(cx).value());
                let short = short_oid(oid);
                let description = locale::interpolate(
                    locale::reflog(if *recovers_old {
                        "branchPreviousAt"
                    } else {
                        "branchCurrentAt"
                    }),
                    |key| (key == "oid").then_some(short.as_str()),
                );
                let submit_name = name.clone();
                let submit_oid = oid.clone();
                let dismiss = panel.clone();
                div()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(description)
                    .child(Input::new(name))
                    .child(dialog_actions(
                        cx,
                        locale::reflog("createBranchButton"),
                        false,
                        ready && !busy,
                        dismiss,
                        move |window, cx| {
                            let value = submit_name.read(cx).value().to_string();
                            if let Some(panel) = panel.upgrade() {
                                panel.update(cx, |panel, cx| {
                                    panel.create_recovery_branch(value, submit_oid.clone(), cx);
                                });
                            }
                            window.close_dialog(cx);
                        },
                    ))
            }
            Recovery::Reset { oid, .. } => {
                let description = locale::reflog("resetDescription");
                let submit_oid = oid.clone();
                let dismiss = panel.clone();
                div()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(description)
                    .child(dialog_actions(
                        cx,
                        locale::reflog("resetConfirm"),
                        true,
                        !busy,
                        dismiss,
                        move |window, cx| {
                            if let Some(panel) = panel.upgrade() {
                                panel
                                    .update(cx, |panel, cx| panel.reset_to(submit_oid.clone(), cx));
                            }
                            window.close_dialog(cx);
                        },
                    ))
            }
        }
    }
}

fn dialog_actions(
    cx: &App,
    confirm: &'static str,
    danger: bool,
    enabled: bool,
    dismiss: WeakEntity<Panel>,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let button = ui::button(cx, confirm, enabled, move |_, window, cx| {
        on_confirm(window, cx)
    });
    let button = if danger {
        ui::danger(cx, button)
    } else {
        ui::primary(cx, button)
    };
    div()
        .flex()
        .gap_2()
        .justify_end()
        .child(ui::button(
            cx,
            locale::common("cancel"),
            true,
            move |_, window, cx| {
                if let Some(panel) = dismiss.upgrade() {
                    panel.update(cx, |panel, cx| {
                        panel.dialog_open = false;
                        cx.notify();
                    });
                }
                window.close_dialog(cx);
            },
        ))
        .child(button)
}

impl Render for Panel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let branch = self
            .owner
            .upgrade()
            .and_then(|owner| owner.read(cx).checkout_branch());
        let desired = reflog_reference(self.branch_scope, branch.as_deref());
        if self.active && !self.refresh_queued && self.reference != desired {
            self.reference = desired;
            self.selected = None;
            self.ai_text = None;
            let panel = cx.entity().downgrade();
            cx.defer(move |cx| {
                if let Some(panel) = panel.upgrade() {
                    panel.update(cx, |panel, cx| panel.refresh(cx));
                }
            });
        }
        let title = locale::sidebar("recovery");
        let expanded = self.expanded;
        let header = crate::empty::disclosure(
            title,
            expanded,
            None,
            cx.listener(|panel, _, _, cx| {
                panel.expanded = !panel.expanded;
                cx.notify();
            }),
        );
        let branch_name = branch.clone();
        let scope = self.branch_scope;
        let selected = self.selected.clone();
        let busy = self.busy;
        let ai_busy = self.ai_busy;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(header)
            .when(expanded, |section| {
                section
                    .when_some(self.load_error.clone(), |section, error| {
                        section.child(
                            div()
                                .px_3()
                                .text_size(px(12.))
                                .text_color(rgb(0xc23d43))
                                .child(error),
                        )
                    })
                    .when_some(branch_name, |section, name| {
                        section.child(scope_switch(scope, name, cx))
                    })
                    .when(self.loading && !self.loaded, |section| {
                        section.child(
                            div()
                                .px_3()
                                .py_1()
                                .text_size(px(12.))
                                .italic()
                                .text_color(rgb(crate::palette::text_secondary()))
                                .child(locale::loading()),
                        )
                    })
                    .when(
                        self.loaded && self.load_error.is_none() && self.entries.is_empty(),
                        |section| {
                            section.child(
                                div()
                                    .px_3()
                                    .py_1()
                                    .text_size(px(12.))
                                    .italic()
                                    .text_color(rgb(crate::palette::text_secondary()))
                                    .child(locale::reflog("empty")),
                            )
                        },
                    )
                    .when(!self.entries.is_empty(), |section| {
                        let selected = selected.clone();
                        section.child(
                            div()
                                .id("reflog-list")
                                .max_h(px(288.))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .children(self.entries.iter().enumerate().map(|(index, entry)| {
                                    reflog_row(index, entry, selected.as_ref(), cx)
                                })),
                        )
                    })
                    .when_some(self.selected_entry().cloned(), |section, entry| {
                        section.child(detail(&entry, busy, ai_busy, self.ai_text.clone(), cx))
                    })
            })
    }
}

fn scope_switch(branch_scope: bool, branch: String, cx: &mut Context<Panel>) -> Div {
    div()
        .px_2()
        .flex()
        .gap_1()
        .child(scope_button(
            "HEAD",
            !branch_scope,
            cx.listener(|panel, _, _, cx| panel.set_scope(false, cx)),
        ))
        .child(scope_button(
            branch,
            branch_scope,
            cx.listener(|panel, _, _, cx| panel.set_scope(true, cx)),
        ))
}

fn scope_button(
    label: impl Into<SharedString>,
    pressed: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(SharedString::from(format!("reflog-scope-{label}")))
        .px_2()
        .h(px(24.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .text_size(px(11.))
        .cursor_pointer()
        .when(pressed, |button| {
            button.bg(rgb(crate::palette::selection()))
        })
        .hover(|button| button.bg(rgb(crate::palette::elevated())))
        .on_click(on_click)
        .child(label)
}

fn reflog_row(
    index: usize,
    entry: &ReflogEntry,
    selected: Option<&EntryKey>,
    cx: &mut Context<Panel>,
) -> AnyElement {
    let key = entry_key(entry);
    let highlighted = selected == Some(&key);
    let action = locale::reflog_action(&entry.action).to_owned();
    let message = entry.message.clone();
    let when = history_time::absolute_timestamp(entry.time).unwrap_or_default();
    let toggle = key.clone();
    div()
        .id(("reflog-row", index))
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .h(px(28.))
        .rounded(px(6.))
        .cursor_pointer()
        .when(highlighted, |row| row.bg(rgb(crate::palette::selection())))
        .hover(|row| row.bg(rgb(crate::palette::elevated())))
        .on_click(cx.listener(move |panel, _, _, cx| panel.toggle(toggle.clone(), cx)))
        .child(
            div()
                .flex_none()
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .child(action),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_size(px(11.))
                .text_color(rgb(crate::palette::text_secondary()))
                .child(message),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(10.))
                .text_color(rgb(crate::palette::text_muted()))
                .child(when),
        )
        .into_any_element()
}

fn detail(
    entry: &ReflogEntry,
    busy: bool,
    ai_busy: bool,
    ai_text: Option<String>,
    cx: &mut Context<Panel>,
) -> Div {
    let action = locale::reflog_action(&entry.action);
    let recovers = recovers_old(&entry.action);
    let suggestion = recovers.then(|| locale::reflog("resetSuggestion"));
    let reset_label = if recovers {
        locale::reflog("resetBackHere")
    } else {
        locale::reflog("resetHere")
    };
    div()
        .mx_2()
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(crate::palette::border()))
        .child(
            div()
                .text_size(px(11.))
                .child(format!("{action} · {}", entry.message)),
        )
        .when_some(suggestion, |body, suggestion| {
            body.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(0xb58105))
                    .child(suggestion),
            )
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .child(small_button(
                    "reflog-branch",
                    locale::reflog("recoveryBranch"),
                    !busy,
                    cx.listener(|panel, _, window, cx| panel.open_branch(window, cx)),
                ))
                .child(small_button(
                    "reflog-reset",
                    reset_label,
                    !busy,
                    cx.listener(|panel, _, window, cx| panel.open_reset(window, cx)),
                ))
                .child(small_button(
                    "reflog-explain",
                    locale::reflog("aiExplain"),
                    !ai_busy,
                    cx.listener(|panel, _, _, cx| panel.explain(cx)),
                )),
        )
        .when(ai_busy, |body| {
            body.child(
                div()
                    .text_size(px(11.))
                    .italic()
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(locale::reflog("thinking")),
            )
        })
        .when_some(ai_text, |body, text| {
            body.child(
                div()
                    .p_2()
                    .rounded(px(6.))
                    .bg(rgb(0xf4f4f5))
                    .text_size(px(11.))
                    .child(text),
            )
        })
}

fn small_button(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui_kit::base::Button {
    gpui_kit::base::Button::new(id)
        .accessibility_label(label)
        .disabled(!enabled)
        .h(px(24.))
        .px_2()
        .text_size(px(11.))
        .child(label)
        .on_click(on_click)
}

#[cfg(test)]
#[path = "reflog_panel_tests.rs"]
mod tests;
