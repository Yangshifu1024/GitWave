use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use gitwave_core::{
    application::{
        AppContext, auto_refresh::Preference, list_repos, sync_ops,
        use_cases::fetch_workspace_repos_read_only,
    },
    domain::workspace::RepoRef,
};
use nsh_base::button;
use nsh_core::{element::Spawned, prelude::*};

#[derive(Clone, Copy)]
pub(crate) struct Refresh {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    workspace: Signal<Option<SharedString>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    running: Signal<Option<Running>>,
}

#[derive(Clone)]
struct Running {
    workspace: SharedString,
    cancel: Arc<AtomicBool>,
}

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl Refresh {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        workspace: Signal<Option<SharedString>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
    ) -> Self {
        Self {
            owner: Owner::current(),
            context,
            workspace,
            busy,
            notice,
            running: signal_with(None, SignalEquals::Never),
        }
    }

    pub(crate) fn watch(
        self,
        preference: Signal<Option<Preference>>,
        finished: impl Fn(&str, Vec<RepoRef>) + Copy + 'static,
    ) {
        let schedule = stored(None::<Spawned<()>>);
        effect(move || {
            if let Some(old) = schedule.replace(None) {
                old.cancel();
            }
            let Some(preference) = preference.get().filter(|value| value.enabled) else {
                self.cancel();
                return;
            };
            let interval = Duration::from_secs(u64::from(preference.minutes) * 60);
            let next = self.owner.run(|| {
                spawn(async move {
                    loop {
                        timer(interval).await;
                        self.start(finished);
                    }
                })
            });
            schedule.replace(Some(next));
        });
    }

    pub(crate) fn controls(self) -> impl IntoElement {
        dynamic(move || {
            let selected = self.workspace.get();
            self.running
                .with(|running| {
                    running
                        .as_ref()
                        .is_some_and(|running| Some(&running.workspace) == selected.as_ref())
                })
                .then(|| {
                    button()
                        .app_class("cursor-pointer disabled:cursor-default")
                        .child(text(|| nsh_core::t!("settings.general.cancelRefresh")))
                        .on_press(move || self.cancel())
                })
        })
    }

    fn cancel(self) {
        if let Some(running) = self.running.get_untracked() {
            running.cancel.store(true, Ordering::Release);
            if self
                .workspace
                .with_untracked(|id| id.as_ref() == Some(&running.workspace))
            {
                self.notice
                    .set(nsh_core::t!("status.sync.cancelling").into());
            }
        }
    }

    fn start(self, finished: impl Fn(&str, Vec<RepoRef>) + Copy + 'static) {
        let (Some(context), Some(workspace)) =
            (self.context.get_untracked(), self.workspace.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.busy.set(true);
        self.notice
            .set(nsh_core::t!("status.sync.refreshing").into());
        self.running.set(Some(Running {
            workspace: workspace.clone(),
            cancel: cancel.clone(),
        }));
        crate::ui::spawn_for(self.owner, async move {
            let _cancel_when_closed = CancelOnDrop(cancel.clone());
            let timed_out = Rc::new(Cell::new(false));
            let timeout = spawn({
                let cancel = cancel.clone();
                let workspace = workspace.clone();
                let timed_out = timed_out.clone();
                async move {
                    timer(sync_ops::WORKSPACE_FETCH_TIMEOUT).await;
                    timed_out.set(true);
                    cancel.store(true, Ordering::Release);
                    if self
                        .workspace
                        .with_untracked(|id| id.as_ref() == Some(&workspace))
                    {
                        self.notice
                            .set(nsh_core::t!("status.sync.refreshTimedOut").into());
                    }
                }
            });
            let target = workspace.to_string();
            let worker_cancel = cancel.clone();
            let result = blocking(move || {
                let _sync = sync_ops::register(&target, &worker_cancel);
                let result = fetch_workspace_repos_read_only(
                    &context,
                    &target,
                    Some(worker_cancel),
                    "nsh-auto-refresh",
                );
                (result, list_repos(&context, target))
            })
            .await;
            timeout.cancel();
            self.running.set(None);
            self.busy.set(false);
            let visible = self
                .workspace
                .with_untracked(|id| id.as_ref() == Some(&workspace));
            let (result, repositories) = match result {
                Ok(result) => result,
                Err(error) => {
                    if visible {
                        self.notice.set(error.to_string().into());
                    }
                    return;
                }
            };
            if let Ok(repositories) = repositories {
                finished(&workspace, repositories);
            }
            if visible && !timed_out.get() {
                let message = if cancel.load(Ordering::Acquire) {
                    nsh_core::t!("status.sync.cancelled")
                } else {
                    match result {
                        Ok(summary) if summary.failed == 0 => {
                            nsh_core::t!("status.sync.refreshedAll", count = summary.succeeded)
                        }
                        Ok(summary) => nsh_core::t!(
                            "status.sync.refreshedAllPartial",
                            ok = summary.succeeded,
                            total = summary.total,
                            failed = summary.failed
                        ),
                        Err(error) => crate::locale::error_message(&error),
                    }
                };
                self.notice.set(message.into());
            }
        });
    }
}
