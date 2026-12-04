use gitwave_core::{
    application::{AppContext, use_cases::selected_repo_path},
    domain::workspace::{RepoRef, RepoStatus},
    infrastructure::git::remote::{
        RemoteInfo, add_remote, edit_remote, list_remote_details, remove_remote_checked,
    },
};
use nsh_base::{context_menu, menu_item};
use nsh_core::{prelude::*, t};

use crate::chrome::{self, glyph};

#[derive(Clone, Copy)]
pub(crate) struct Remotes {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    session: Signal<Option<RepoRef>>,
    expanded: Signal<bool>,
    request: Signal<u64>,
    loading: Signal<bool>,
    list_error: Signal<Option<SharedString>>,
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
            expanded: signal(false),
            request: signal(0),
            loading: signal(false),
            list_error: signal(None),
            entries: signal(Vec::new()),
            original: signal(None),
            name: signal(String::new()),
            fetch_url: signal(String::new()),
            push_url: signal(String::new()),
            confirming: signal(false),
            error: signal(None),
        }
    }

    pub(crate) fn controls(
        self,
        refresh: impl Fn() + Copy + 'static,
        fetch: impl Fn(String) + Copy + 'static,
    ) -> impl IntoElement {
        effect(move || {
            let target = self.repository.get();
            self.session.set(None);
            self.entries.set(Vec::new());
            self.request
                .update(|request| *request = request.wrapping_add(1));
            self.loading.set(false);
            self.list_error.set(None);
            self.expanded.set(false);
            if let Some(target) = target.filter(|repo| repo.status != RepoStatus::Missing) {
                self.load(target);
            }
        });
        let unavailable = move || {
            self.busy.get()
                || self.repository.with(|repo| {
                    repo.as_ref()
                        .is_none_or(|repo| repo.status == RepoStatus::Missing)
                })
        };
        let header = chrome::resource_disclosure(self.expanded, || t!("remotes.title"))
            .disabled(unavailable)
            .on_press(move || {
                self.expanded.update(|expanded| *expanded = !*expanded);
                if self.expanded.get_untracked()
                    && let Some(target) = self.repository.get_untracked()
                {
                    self.load(target);
                }
            });
        view()
            .child(
                context_menu()
                    .w_full()
                    .trigger(header)
                    .popup_class("rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-md")
                    .child(
                        menu_item()
                            .app_class("rounded-sm px-2 py-1 focus:bg-accent disabled:opacity-40")
                            .child(text(|| t!("remotes.actions.add")))
                            .disabled(unavailable)
                            .on_select(move || self.open(None, false)),
                    ),
            )
            .child(dynamic(move || {
                let target = self.repository.get()?;
                self.expanded.get().then(|| {
                    view()
                        .gap_1()
                        .child(self.list_error.get().map(crate::ui::dialog_error))
                        .child((!self.loading.get() && self.entries.with(Vec::is_empty) && self.list_error.with(Option::is_none))
                            .then(|| text(|| t!("remotes.empty")).app_class("px-2 text-[11px] italic text-muted-foreground")))
                        .children(self.entries.get().into_iter().map(|remote| self.row(target.clone(), remote, fetch)))
                })
            }))
            .child(dynamic(move || {
                self.session.get().map(|_| self.editor(refresh))
            }))
    }

    fn row(
        self,
        target: RepoRef,
        remote: RemoteInfo,
        fetch: impl Fn(String) + Copy + 'static,
    ) -> impl IntoElement {
        let url = remote.fetch_url.clone();
        let name = remote.name.clone();
        let edit = remote.clone();
        let fetch_target = target.clone();
        let edit_target = target.clone();
        let label = |label: &'static str| {
            menu_item()
                .app_class("rounded-sm px-2 py-1 focus:bg-accent disabled:opacity-40")
                .disabled(self.busy)
                .child(text(move || t!(label)))
        };
        context_menu()
            .w_full()
            .min_w(px(0.0))
            .popup_class(
                "rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-md",
            )
            .trigger(
                view()
                    .min_w(px(0.0))
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .app_class("rounded-sm px-2 py-1 hover:bg-sidebar-accent")
                    .child(chrome::icon(glyph::GLOBE, 12.0))
                    .child(
                        view()
                            .min_w(px(0.0))
                            .flex_1()
                            .child(
                                text(remote.name.clone())
                                    .truncate()
                                    .app_class("text-[12px]"),
                            )
                            .child(
                                text(move || url.clone().unwrap_or_else(|| t!("remotes.noUrl")))
                                    .truncate()
                                    .app_class("text-[10px] text-muted-foreground"),
                            ),
                    ),
            )
            .child(label("remotes.actions.fetch").on_select(move || {
                if self.is_current(&fetch_target) {
                    fetch(name.clone());
                }
            }))
            .child(label("remotes.actions.edit").on_select(move || {
                if self.is_current(&edit_target) {
                    self.open(Some(edit.clone()), false);
                }
            }))
            .child(label("common.remove").on_select(move || {
                if self.is_current(&target) {
                    self.open(Some(remote.clone()), true);
                }
            }))
    }

    fn open(self, original: Option<RemoteInfo>, removing: bool) {
        let Some(target) = self
            .repository
            .get_untracked()
            .filter(|repo| repo.status != RepoStatus::Missing)
        else {
            return;
        };
        if self.busy.get_untracked() || self.session.get_untracked().is_some() {
            return;
        }
        self.load_form(original);
        self.confirming.set(removing);
        self.session.set(Some(target));
    }

    fn load(self, target: RepoRef) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.loading.get_untracked() {
            return;
        }
        self.loading.set(true);
        self.list_error.set(None);
        let request = self.request.get_untracked().wrapping_add(1);
        self.request.set(request);
        let check = target.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                let path = selected_repo_path(&context, &check.workspace_id, &check.id)?;
                list_remote_details(&context.open_repo(&path)?)
            })
            .await;
            if !self.is_current(&target) || self.request.get_untracked() != request {
                return;
            }
            self.loading.set(false);
            match result {
                Ok(Ok(entries)) => self.entries.set(entries),
                Ok(Err(error)) => self.list_error.set(Some(error.to_string().into())),
                Err(error) => self.list_error.set(Some(error.to_string().into())),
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
        let title = move || match self.original.get() {
            Some(remote) if self.confirming.get() => t!("remotes.delete.title", name = remote.name),
            Some(remote) => t!("remotes.edit.title", name = remote.name),
            None => t!("remotes.add.title"),
        };
        crate::ui::dialog()
            .label(title)
            .on_cancel(move || self.close())
            .child(crate::ui::dialog_body(
                view()
                    .gap_3()
                    .p_4()
                    .child(crate::ui::dialog_heading(title, move || self.close()))
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(dynamic(move || {
                        if self.confirming.get() {
                            return text(|| t!("remotes.delete.description")).into_element();
                        }
                        view()
                            .gap_2()
                            .child(text(|| t!("remotes.edit.name")))
                            .child(
                                crate::ui::dialog_input()
                                    .label(|| t!("remotes.edit.name"))
                                    .placeholder(|| t!("remotes.add.namePlaceholder"))
                                    .value(self.name)
                                    .readonly(self.busy)
                                    .on_change(move |value: &str| self.name.set(value.to_owned())),
                            )
                            .child(text(|| t!("remotes.edit.fetchPlaceholder")))
                            .child(
                                crate::ui::dialog_input()
                                    .label(|| t!("remotes.edit.fetchPlaceholder"))
                                    .placeholder(|| t!("remotes.add.urlPlaceholder"))
                                    .value(self.fetch_url)
                                    .readonly(self.busy)
                                    .on_change(move |value: &str| {
                                        self.fetch_url.set(value.to_owned())
                                    }),
                            )
                            .child(self.original.with(Option::is_some).then(|| {
                                view()
                                    .gap_1()
                                    .child(text(|| t!("remotes.edit.pushPlaceholder")))
                                    .child(
                                        crate::ui::dialog_input()
                                            .label(|| t!("remotes.edit.pushPlaceholder"))
                                            .placeholder(|| t!("remotes.edit.useFetch"))
                                            .value(self.push_url)
                                            .readonly(self.busy)
                                            .on_change(move |value: &str| {
                                                self.push_url.set(value.to_owned())
                                            }),
                                    )
                            }))
                            .into_element()
                    }))
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| t!("common.cancel")))
                                    .disabled(self.busy)
                                    .on_press(move || self.close()),
                            )
                            .child(dynamic(move || {
                                if self.confirming.get() {
                                    return crate::ui::dialog_danger()
                                        .child(text(|| t!("common.remove")))
                                        .disabled(self.busy)
                                        .on_press(move || {
                                            if let Some(remote) = self.original.get_untracked() {
                                                self.apply(Edit::Remove(remote), refresh);
                                            }
                                        })
                                        .into_element();
                                }
                                crate::ui::dialog_primary()
                                    .child(text(move || {
                                        if self.original.with(Option::is_some) {
                                            t!("common.save")
                                        } else {
                                            t!("remotes.actions.add")
                                        }
                                    }))
                                    .disabled(move || {
                                        self.busy.get()
                                            || self.name.with(|value| value.trim().is_empty())
                                            || self.fetch_url.with(|value| value.trim().is_empty())
                                    })
                                    .on_press(move || self.save(refresh))
                                    .into_element()
                            })),
                    ),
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
                    self.notice.set(t!("remotes.changed").into());
                    self.loading.set(false);
                    self.load(target);
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn is_current(self, target: &RepoRef) -> bool {
        self.repository
            .with_untracked(|repo| repo.as_ref().is_some_and(|repo| repo == target))
    }

    fn close(self) {
        if !self.busy.get_untracked() {
            self.session.set(None);
        }
    }
}
