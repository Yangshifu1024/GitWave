use gitwave_core::{
    application::{AppContext, use_cases::selected_repo_path},
    domain::workspace::{RepoRef, RepoStatus},
    infrastructure::git::remote::{
        RemoteInfo, add_remote, edit_remote, list_remote_details, remove_remote_checked,
    },
};
use nsh_base::{SelectItem, SelectValue};
use nsh_core::prelude::*;

#[derive(Clone, Copy)]
pub(crate) struct Remotes {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    session: Signal<Option<RepoRef>>,
    entries: Signal<Vec<RemoteInfo>>,
    original: Signal<Option<RemoteInfo>>,
    name: Signal<String>,
    fetch_url: Signal<String>,
    push_url: Signal<String>,
    confirming: Signal<bool>,
    error: Signal<Option<SharedString>>,
}

enum Edit {
    Add {
        name: String,
        url: String,
    },
    Update {
        original: RemoteInfo,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    },
    Remove(RemoteInfo),
}

impl Remotes {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repository: Signal<Option<RepoRef>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
    ) -> Self {
        Self {
            owner: Owner::current(),
            context,
            repository,
            busy,
            notice,
            session: signal_with(None, SignalEquals::Never),
            entries: signal(Vec::new()),
            original: signal(None),
            name: signal(String::new()),
            fetch_url: signal(String::new()),
            push_url: signal(String::new()),
            confirming: signal(false),
            error: signal(None),
        }
    }

    pub(crate) fn controls(self, refresh: impl Fn() + Copy + 'static) -> impl IntoElement {
        effect(move || {
            let _ = self.repository.get();
            self.session.set(None);
        });
        view()
            .child(
                crate::chrome::resource_button()
                    .child(text(|| nsh_core::t!("remotes.title")))
                    .disabled(move || {
                        self.busy.get()
                            || self.repository.with(|repo| {
                                repo.as_ref()
                                    .is_none_or(|repo| repo.status == RepoStatus::Missing)
                            })
                    })
                    .on_press(move || self.open()),
            )
            .child(dynamic(move || {
                self.session.get().map(|_| self.editor(refresh))
            }))
    }

    fn open(self) {
        let Some((context, target)) = self
            .context
            .get_untracked()
            .zip(self.repository.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        let workspace = target.workspace_id.clone();
        let id = target.id.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                let path = selected_repo_path(&context, &workspace, &id)?;
                list_remote_details(&context.open_repo(&path)?)
            })
            .await;
            self.busy.set(false);
            if !self.is_current(&target) {
                return;
            }
            match result {
                Ok(Ok(entries)) => {
                    let original = entries.first().cloned();
                    self.entries.set(entries);
                    self.load_form(original);
                    self.session.set(Some(target));
                }
                Ok(Err(error)) => self.notice.set(error.to_string().into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn load_form(self, original: Option<RemoteInfo>) {
        self.name.set(
            original
                .as_ref()
                .map(|remote| remote.name.clone())
                .unwrap_or_default(),
        );
        self.fetch_url.set(
            original
                .as_ref()
                .and_then(|remote| remote.fetch_url.clone())
                .unwrap_or_default(),
        );
        self.push_url.set(
            original
                .as_ref()
                .and_then(|remote| remote.push_url.clone())
                .unwrap_or_default(),
        );
        self.original.set(original);
        self.confirming.set(false);
        self.error.set(None);
    }

    fn editor(self, refresh: impl Fn() + Copy + 'static) -> impl IntoElement {
        crate::ui::dialog()
            .label(|| nsh_core::t!("remotes.title"))
            .on_cancel(move || self.close())
            .child(crate::ui::dialog_body(
                view()
                    .gap_3()
                    .p_4()
                    .child(crate::ui::dialog_heading(
                        || nsh_core::t!("remotes.title"),
                        move || self.close(),
                    ))
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(
                        crate::ui::dialog_select("Select remote", move || {
                            self.original.with(|remote| {
                                remote.as_ref().map(|remote| remote.name.clone().into())
                            })
                        })
                        .items(move || {
                            self.entries.with(|entries| {
                                entries
                                    .iter()
                                    .map(|remote| {
                                        SelectItem::new(remote.name.clone(), remote.name.clone())
                                    })
                                    .collect::<Vec<_>>()
                            })
                        })
                        .value(move || {
                            SelectValue::from(self.original.with(|remote| {
                                remote
                                    .as_ref()
                                    .map(|remote| SharedString::from(remote.name.clone()))
                            }))
                        })
                        .disabled(move || self.busy.get() || self.entries.with(Vec::is_empty))
                        .on_change(move |value: &Option<SharedString>| {
                            if let Some(remote) = self.entries.with_untracked(|entries| {
                                entries
                                    .iter()
                                    .find(|remote| Some(remote.name.as_str()) == value.as_deref())
                                    .cloned()
                            }) {
                                self.load_form(Some(remote));
                            }
                        }),
                    )
                    .child(
                        crate::ui::dialog_primary()
                            .child(text(|| nsh_core::t!("remotes.actions.add")))
                            .disabled(self.busy)
                            .on_press(move || self.load_form(None)),
                    )
                    .child(text(|| nsh_core::t!("remotes.edit.name")))
                    .child(
                        crate::ui::dialog_input()
                            .label(|| nsh_core::t!("remotes.edit.name"))
                            .value(self.name)
                            .readonly(self.busy)
                            .on_change(move |value: &str| self.name.set(value.to_owned())),
                    )
                    .child(text(|| nsh_core::t!("remotes.edit.fetchPlaceholder")))
                    .child(
                        crate::ui::dialog_input()
                            .label(|| nsh_core::t!("remotes.edit.fetchPlaceholder"))
                            .value(self.fetch_url)
                            .readonly(self.busy)
                            .on_change(move |value: &str| self.fetch_url.set(value.to_owned())),
                    )
                    .child(dynamic(move || {
                        self.original.with(Option::is_some).then(|| {
                            view()
                                .gap_1()
                                .child(text(|| nsh_core::t!("remotes.edit.pushPlaceholder")))
                                .child(
                                    crate::ui::dialog_input()
                                        .label(|| nsh_core::t!("remotes.edit.pushPlaceholder"))
                                        .placeholder(|| nsh_core::t!("remotes.edit.useFetch"))
                                        .value(self.push_url)
                                        .readonly(self.busy)
                                        .on_change(move |value: &str| {
                                            self.push_url.set(value.to_owned())
                                        }),
                                )
                        })
                    }))
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_primary()
                                    .child(text(move || {
                                        if self.original.with(Option::is_some) {
                                            "Save Remote"
                                        } else {
                                            "Add Remote"
                                        }
                                    }))
                                    .disabled(move || {
                                        self.busy.get()
                                            || self.confirming.get()
                                            || self.name.with(|value| value.trim().is_empty())
                                            || self.fetch_url.with(|value| value.trim().is_empty())
                                    })
                                    .on_press(move || self.save(refresh)),
                            )
                            .child(
                                crate::ui::dialog_danger()
                                    .child(text(|| nsh_core::t!("common.remove")))
                                    .disabled(move || {
                                        self.busy.get()
                                            || self.confirming.get()
                                            || self.original.with(Option::is_none)
                                    })
                                    .on_press(move || self.confirming.set(true)),
                            )
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("common.close")))
                                    .disabled(self.busy)
                                    .on_press(move || self.close()),
                            ),
                    )
                    .child(dynamic(move || {
                        self.confirming
                            .get()
                            .then(|| self.original.get())
                            .flatten()
                            .map(|remote| {
                                let name = remote.name.clone();
                                crate::ui::confirm(
                                    format!(
                                        "Remove remote {name} and its remote-tracking branches?"
                                    ),
                                    "Remove Remote",
                                    true,
                                    move || self.apply(Edit::Remove(remote.clone()), refresh),
                                    move || self.confirming.set(false),
                                )
                            })
                    })),
                490.0,
            ))
    }

    fn save(self, refresh: impl Fn() + Copy + 'static) {
        let name = self.name.get_untracked().trim().to_owned();
        let fetch_url = self.fetch_url.get_untracked().trim().to_owned();
        let push_url = self.push_url.get_untracked().trim().to_owned();
        let edit = match self.original.get_untracked() {
            Some(original) => Edit::Update {
                original,
                name,
                fetch_url,
                push_url: (!push_url.is_empty()).then_some(push_url),
            },
            None => Edit::Add {
                name,
                url: fetch_url,
            },
        };
        self.apply(edit, refresh);
    }

    fn apply(self, edit: Edit, refresh: impl Fn() + Copy + 'static) {
        let Some((context, target)) = self
            .context
            .get_untracked()
            .zip(self.session.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || !self.is_current(&target) {
            return;
        }
        self.busy.set(true);
        self.confirming.set(false);
        self.error.set(None);
        let workspace = target.workspace_id.clone();
        let id = target.id.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                let path = selected_repo_path(&context, &workspace, &id)?;
                let repo = context.open_repo(&path)?;
                match edit {
                    Edit::Add { name, url } => add_remote(&repo, &name, &url),
                    Edit::Update {
                        original,
                        name,
                        fetch_url,
                        push_url,
                    } => edit_remote(&repo, &original, &name, &fetch_url, push_url.as_deref()),
                    Edit::Remove(original) => remove_remote_checked(&repo, &original),
                }
            })
            .await;
            self.busy.set(false);
            if !self.is_current(&target) {
                return;
            }
            refresh();
            match result {
                Ok(Ok(())) => {
                    self.session.set(None);
                    self.notice.set(nsh_core::t!("remotes.changed").into());
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn is_current(self, target: &RepoRef) -> bool {
        self.repository.with_untracked(|repo| {
            repo.as_ref()
                .is_some_and(|repo| repo.id == target.id && repo.path == target.path)
        })
    }

    fn close(self) {
        if !self.busy.get_untracked() {
            self.session.set(None);
        }
    }
}
