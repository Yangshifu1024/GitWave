use std::path::Path;

use gitwave_core::application::{
    AppContext,
    use_cases::{get_gitignore, write_gitignore},
};
use gitwave_core::domain::{working_copy::FileStatusKind, workspace::RepoRef};
use gitwave_core::infrastructure::git::{git2_adapter::open_local, working_copy};
use nsh_base::{HandleEdge, radio, radio_group, resize_handle};
use nsh_core::{geometry::Axis, prelude::*};

use crate::ui;

#[derive(Clone, Copy)]
pub(crate) struct IgnoreRules {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    active: Signal<Option<RepoRef>>,
    notice: Signal<SharedString>,
    writing: Signal<bool>,
    request: Signal<u64>,
    session: Signal<Option<Session>>,
    draft: Signal<String>,
    scope: Signal<&'static str>,
    error: Signal<Option<SharedString>>,
}

#[derive(Clone)]
enum Session {
    Edit { target: RepoRef, original: String },
    Ignore { target: RepoRef, path: String },
}

impl Session {
    fn target(&self) -> &RepoRef {
        match self {
            Self::Edit { target, .. } | Self::Ignore { target, .. } => target,
        }
    }
}

impl IgnoreRules {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        active: Signal<Option<RepoRef>>,
        notice: Signal<SharedString>,
        writing: Signal<bool>,
    ) -> Self {
        Self {
            owner: Owner::current(),
            context,
            active,
            notice,
            writing,
            request: signal(0),
            session: signal_with(None, SignalEquals::Never),
            draft: signal(String::new()),
            scope: signal("file"),
            error: signal(None),
        }
    }

    pub(crate) fn close(self) {
        self.request
            .update(|request| *request = request.wrapping_add(1));
        self.session.set(None);
        self.error.set(None);
    }

    pub(crate) fn edit(self) {
        let Some((context, target)) = self
            .context
            .get_untracked()
            .zip(self.active.get_untracked())
        else {
            return;
        };
        if self.writing.get_untracked() {
            return;
        }
        self.close();
        let request = self.request.get_untracked();
        let repo = target.clone();
        ui::spawn_for(self.owner, async move {
            let result =
                blocking(move || get_gitignore(&context, &repo.workspace_id, Some(&repo.id))).await;
            if self.request.get_untracked() != request || !self.is_current(&target) {
                return;
            }
            match result {
                Ok(Ok(original)) => {
                    self.draft.set(original.clone());
                    self.session.set(Some(Session::Edit { target, original }));
                }
                Ok(Err(error)) => self.notice.set(error.to_string().into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    pub(crate) fn ignore(self, path: String) {
        let Some(target) = self.active.get_untracked() else {
            return;
        };
        if self.writing.get_untracked() || path == ".gitignore" {
            return;
        }
        self.close();
        self.scope.set("file");
        self.session.set(Some(Session::Ignore { target, path }));
    }

    pub(crate) fn dialogs(self, refresh: impl Fn() + Copy + 'static) -> impl IntoElement {
        dynamic(move || {
            self.session.get().map(|session| match &session {
                Session::Edit { .. } => self.editor(session, refresh).into_element(),
                Session::Ignore { path, .. } => self.confirm_ignore(session.clone(), path, refresh),
            })
        })
    }

    fn editor(self, session: Session, refresh: impl Fn() + Copy + 'static) -> impl IntoElement {
        crate::ui::titled_dialog(
            || nsh_core::t!("repo.gitignore.title"),
            move || self.cancel(),
            640.0,
            |body| {
                body.child(ui::dialog_description(|| {
                    nsh_core::t!("repo.gitignore.description")
                }))
                .child(self.rule_editor())
                .child(dynamic(move || {
                    self.error.get().map(crate::ui::dialog_error)
                }))
                .child(
                    ui::dialog_actions()
                        .mt_3()
                        .child(self.cancel_button())
                        .child(
                            crate::ui::dialog_primary()
                                .child(text(move || {
                                    if self.writing.get() {
                                        nsh_core::t!("repo.gitignore.saving")
                                    } else {
                                        nsh_core::t!("common.save")
                                    }
                                }))
                                .disabled(self.writing)
                                .on_press(move || self.save(session.clone(), refresh)),
                        ),
                )
            },
        )
    }

    fn rule_editor(self) -> impl IntoElement {
        let height = signal(298.0_f32);
        let before_drag = stored(298.0);
        let maximum = || (nsh_core::element::window().height.0 - 176.0).max(76.0);
        let visible_height = move || height.get().min(maximum());
        let code_size = crate::appearance::code_size();
        view()
            .app_class("relative rounded-xl bg-muted p-3 pb-4")
            .child(
                ui::dialog_input()
                    .label(|| nsh_core::t!("repo.gitignore.rules"))
                    .app_class("font-mono rounded-md border border-input bg-popover px-2.5 py-2")
                    .text_size(code_size)
                    .multiline(true)
                    .h(move || px(visible_height()))
                    .value(self.draft)
                    .readonly(self.writing)
                    .on_change(move |text: &str| self.draft.set(text.to_owned())),
            )
            .child(
                resize_handle()
                    .axis(Axis::Vertical)
                    .edge(HandleEdge::Trailing)
                    .accessibility_label(|| Some(nsh_core::t!("repo.gitignore.rules").into()))
                    .thumb_class("bg-border group-hover:bg-ring group-active:bg-ring")
                    .on_drag_start(move || {
                        before_drag.replace(visible_height());
                    })
                    .on_drag_move(move |offset: &Points| {
                        height.set((before_drag.get() + offset.0).clamp(76.0, maximum()));
                    }),
            )
    }

    fn confirm_ignore(
        self,
        session: Session,
        path: &str,
        refresh: impl Fn() + Copy + 'static,
    ) -> AnyElement {
        let options = patterns(path);
        let close = move || self.cancel();
        crate::ui::dialog()
            .label(|| nsh_core::t!("changes.ignore.title"))
            .on_cancel(close)
            .child(ui::dialog_body_with_backdrop(
                view()
                    .p_4()
                    .gap_3()
                    .child(ui::dialog_heading_with_close(
                        || nsh_core::t!("changes.ignore.title"),
                        move || self.cancel(),
                        self.writing,
                    ))
                    .child(ui::dialog_description(|| nsh_core::t!("changes.ignore.description")))
                    .child(
                        radio_group()
                            .accessibility_label(|| Some(nsh_core::t!("changes.ignore.scopeLabel").into()))
                            .app_class("gap-1 rounded-xl bg-muted p-3")
                            .children(options.into_iter().map(|(id, label, pattern)| {
                                radio()
                                    .checked(move || self.scope.get() == id)
                                    .disabled(self.writing)
                                    .app_class("h-[38px] w-full flex-row items-center justify-between gap-3 rounded-md border border-border px-3 checked:border-ring checked:bg-accent")
                                    .on_change(move |checked: &bool| {
                                        if *checked {
                                            self.scope.set(id);
                                        }
                                    })
                                    .child(text(move || nsh_core::t!(label)).flex_none())
                                    .child(text(pattern).min_w(px(0.0)).app_class("font-mono text-xs text-muted-foreground").truncate())
                            })),
                    )
                    .child(dynamic(move || self.error.get().map(crate::ui::dialog_error)))
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .mt_3()
                            .child(self.cancel_button().min_w(px(0.0)).flex_1().flex_grow(3.0))
                            .child(
                                crate::ui::dialog_primary()
                                    .min_w(px(0.0))
                                    .flex_1()
                                    .flex_grow(7.0)
                                    .child(text(|| nsh_core::t!("common.add")))
                                    .disabled(self.writing)
                                    .on_press(move || self.save(session.clone(), refresh)),
                            ),
                    ),
                480.0,
                true,
                close,
            ))
            .into_element()
    }

    fn cancel_button(self) -> nsh_base::ButtonElement {
        ui::dialog_cancel()
            .disabled(self.writing)
            .on_press(move || self.cancel())
    }

    fn cancel(self) {
        if !self.writing.get_untracked() {
            self.close();
        }
    }

    fn is_current(self, target: &RepoRef) -> bool {
        self.active.with_untracked(|current| {
            current
                .as_ref()
                .is_some_and(|current| current.id == target.id && current.path == target.path)
        })
    }

    fn save(self, session: Session, refresh: impl Fn() + 'static) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.writing.get_untracked() || !self.is_current(session.target()) {
            return;
        }
        let request = self.request.get_untracked();
        let draft = self.draft.get_untracked();
        let scope = self.scope.get_untracked();
        self.writing.set(true);
        self.error.set(None);
        ui::spawn_for(self.owner, async move {
            let result = blocking(move || write_rules(&context, session, draft, scope)).await;
            self.writing.set(false);
            if self.request.get_untracked() != request {
                return;
            }
            match result {
                Ok(Ok(())) => {
                    self.close();
                    refresh();
                    self.notice.set(nsh_core::t!("repo.gitignore.saved").into());
                }
                Ok(Err(error)) => self.error.set(Some(error.into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }
}

fn write_rules(
    context: &AppContext,
    session: Session,
    draft: String,
    scope: &str,
) -> Result<(), String> {
    match session {
        Session::Edit { target, original } => {
            let fresh = get_gitignore(context, &target.workspace_id, Some(&target.id))
                .map_err(|error| error.to_string())?;
            if fresh != original {
                return Err(
                    "The .gitignore changed on disk. Reopen the editor to review it.".into(),
                );
            }
            write_gitignore(context, &target.workspace_id, Some(&target.id), &draft)
                .map_err(|error| error.to_string())
        }
        Session::Ignore { target, path } => {
            let repository =
                open_local(Path::new(&target.path)).map_err(|error| error.to_string())?;
            let status =
                working_copy::status(&repository, &target.id).map_err(|error| error.to_string())?;
            if !status.files.iter().any(|file| {
                file.path == path && file.kind == FileStatusKind::Untracked && !file.staged
            }) {
                return Err("The selected file is no longer untracked.".into());
            }
            let Some((_, _, pattern)) = patterns(&path).into_iter().find(|(id, _, _)| *id == scope)
            else {
                return Err("Choose an ignore pattern.".into());
            };
            working_copy::ignore_path(&repository, &pattern).map_err(|error| error.to_string())
        }
    }
}

fn patterns(path: &str) -> Vec<(&'static str, &'static str, String)> {
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let mut options = vec![(
        "file",
        "changes.ignore.filePath",
        format!("/{}", literal(path)),
    )];
    if !parent.is_empty() {
        options.push((
            "folder",
            "changes.ignore.directory",
            format!("/{}/", literal(parent)),
        ));
    }
    if let Some(dot) = name.rfind('.').filter(|&dot| dot > 0) {
        options.push((
            "extension",
            "changes.ignore.extension",
            format!("*{}", literal(&name[dot..])),
        ));
    }
    options
}

fn literal(path: &str) -> String {
    let mut escaped = String::with_capacity(path.len());
    for character in path.chars() {
        if matches!(character, '\\' | '[' | ']' | '*' | '?' | ' ') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}
