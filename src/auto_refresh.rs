//! Settings persistence and the native workspace refresh scheduler.
use crate::{Workbench, data, locale, status};
use gitwave_core::{
    application::{
        sync_ops,
        use_cases::{AppContext, fetch_workspace_repos_read_only},
    },
    domain::{
        error::{AppError, Result},
        error_codes::git::SYNC_TIMEOUT,
        workspace::RepoStatus,
    },
    infrastructure::persistence::AppSettingsRepository,
};
use gpui_kit::*;
use serde_json::{Value, json};
use std::{
    future::{Future, poll_fn},
    pin::pin,
    sync::atomic::Ordering,
    task::Poll,
    time::Duration,
};

const KEY: &str = "auto_refresh";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Preference {
    pub enabled: bool,
    pub minutes: u32,
}

impl Default for Preference {
    fn default() -> Self {
        Self {
            enabled: false,
            minutes: 5,
        }
    }
}

pub(crate) fn minutes(raw: &str) -> u32 {
    raw.trim_matches(crate::locale::web_whitespace)
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
        .map_or(Preference::default().minutes, |number| {
            number.round().clamp(1., 1440.) as u32
        })
}

pub(crate) fn import_if_absent(
    settings: &gitwave_core::infrastructure::persistence::SqliteAppSettingsRepo,
    prefs: &crate::preferences::Preferences,
) -> Result<()> {
    let enabled = prefs.appearance("gitwave-auto-refresh");
    let interval = prefs.appearance("gitwave-auto-refresh-interval");
    if enabled.is_none() && interval.is_none() {
        return Ok(());
    }
    if settings.get(KEY)?.is_some() {
        return Ok(());
    }
    let value = json!({
        "enabled": enabled == Some("true"),
        "interval_minutes": interval
            .and_then(|minutes| minutes.parse::<u32>().ok())
            .unwrap_or(Preference::default().minutes),
    });
    settings.set(KEY, &value.to_string())
}

fn load(core: &AppContext) -> Result<Preference> {
    let stored = core
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(KEY)?;
    let value = stored
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or_default();
    let interval = &value["interval_minutes"];
    Ok(Preference {
        enabled: value["enabled"].as_bool().unwrap_or(false),
        minutes: interval
            .as_str()
            .map(minutes)
            .or_else(|| interval.as_f64().map(|n| minutes(&n.to_string())))
            .unwrap_or(Preference::default().minutes),
    })
}

pub(crate) struct State {
    core: AppContext,
    pub current: Preference,
    pub saved: Preference,
    pub error: Option<AppError>,
    write: Option<Task<()>>,
}

impl State {
    pub fn new(core: AppContext) -> Self {
        let result = load(&core);
        let current = result.as_ref().copied().unwrap_or_default();
        Self {
            core,
            current,
            saved: current,
            error: result.err(),
            write: None,
        }
    }

    pub(crate) fn change(&mut self, preference: Preference, cx: &mut Context<Self>) {
        if self.current != preference {
            self.current = preference;
            self.error = None;
            self.persist(cx);
            cx.notify();
        }
    }

    fn persist(&mut self, cx: &mut Context<Self>) {
        if self.write.is_some() || self.saved == self.current {
            return;
        }
        let attempted = self.current;
        let core = self.core.clone();
        let task = cx.background_executor().spawn(async move {
            let value =
                json!({"enabled": attempted.enabled, "interval_minutes": attempted.minutes});
            core.app_settings
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .set(KEY, &value.to_string())
        });
        self.write = Some(cx.spawn(async move |state, cx| {
            let result = task.await;
            _ = state.update(cx, |state, cx| {
                state.write = None;
                match result {
                    Ok(()) => state.saved = attempted,
                    Err(error) if state.current == attempted => {
                        state.error = Some(error);
                        state.current = state.saved;
                    }
                    Err(_) => {}
                }
                state.persist(cx);
                cx.notify();
            });
        }));
    }
}

impl Workbench {
    pub(super) fn reprobe_selected_workspace(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self
            .workspace
            .and_then(|index| self.catalog.workspaces.get(index))
        else {
            return;
        };
        let workspace = ws.id.clone();
        let paths = repository_paths(ws);
        let task = cx
            .background_executor()
            .spawn(async move { probe_paths(paths) });
        self.refresh_presence = Some(cx.spawn(async move |owner, cx| {
            let presence = task.await;
            _ = owner.update(cx, |view, cx| {
                view.refresh_presence = None;
                view.apply_refresh_presence(&workspace, presence, cx);
            });
        }));
    }

    pub(super) fn schedule_refresh(&mut self, cx: &mut Context<Self>) {
        let pref = self.auto_refresh.read(cx).saved;
        let period = pref
            .enabled
            .then_some(Duration::from_secs(u64::from(pref.minutes) * 60));
        if self.refresh_period == period {
            return;
        }
        self.refresh_period = period;
        self.refresh_timer = period.map(|period| {
            cx.spawn(async move |owner, cx| {
                loop {
                    cx.background_executor().timer(period).await;
                    if owner
                        .update(cx, |view, cx| view.refresh_workspace(cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
        });
    }

    fn refresh_workspace(&mut self, cx: &mut Context<Self>) {
        let state = self.auto_refresh.read(cx);
        if !state.current.enabled || state.current != state.saved {
            return;
        }
        if let Some(active) = self.active_repo().cloned() {
            active.update(cx, |view, cx| view.workspace_refreshed(cx));
        }
        let Some(ws) = self
            .workspace
            .and_then(|idx| self.catalog.workspaces.get(idx))
        else {
            return;
        };
        let workspace = ws.id.clone();
        if self.workspace_refresh.contains(&workspace) {
            return;
        }
        let Some(cancel) = status::begin_sync(locale::sync("refreshing").into(), cx) else {
            return;
        };
        let guard = sync_ops::register(&workspace, &cancel);
        let worker_cancel = cancel.clone();
        let target = workspace.clone();
        let core = self.catalog.context.clone();
        let paths = repository_paths(ws);
        let executor = cx.background_executor();
        let timeout = executor.timer(sync_ops::WORKSPACE_FETCH_TIMEOUT);
        let task = executor.spawn(async move {
            let _guard = guard;
            let result = fetch_workspace_repos_read_only(
                &core,
                &target,
                Some(worker_cancel),
                "gpui-auto-refresh",
            );
            (result, probe_paths(paths))
        });
        self.workspace_refresh.insert(workspace.clone());
        cx.spawn(async move |owner, cx| {
            let mut worker = pin!(task);
            let mut timeout = pin!(timeout);
            let timed_or_result = poll_fn(|cx| {
                if let Poll::Ready(result) = worker.as_mut().poll(cx) {
                    return Poll::Ready(Some(result));
                }
                if timeout.as_mut().poll(cx).is_ready() {
                    cancel.store(true, Ordering::Relaxed);
                    return Poll::Ready(None);
                }
                Poll::Pending
            })
            .await;
            _ = owner.update(cx, |view, cx| {
                status::end_sync(cx);
                if !view
                    .workspace
                    .is_some_and(|idx| view.catalog.workspaces[idx].id == workspace)
                {
                    return;
                }
                match &timed_or_result {
                    None => {
                        let seconds = sync_ops::WORKSPACE_FETCH_TIMEOUT.as_secs().to_string();
                        let error = AppError::network_with(
                            SYNC_TIMEOUT,
                            "workspace fetch timed out",
                            &[("seconds", seconds)],
                        );
                        status::notice(locale::app_error(&error), false, cx);
                    }
                    Some(_) if cancel.load(Ordering::Relaxed) => {
                        status::sync_info(locale::sync("cancelled"), cx)
                    }
                    Some((Ok(summary), _)) if summary.failed == 0 => {
                        status::notice(
                            locale::sync("refreshedAll")
                                .replace("{{count}}", &summary.succeeded.to_string()),
                            true,
                            cx,
                        );
                    }
                    Some((Ok(summary), _)) => status::sync_info(
                        locale::sync("refreshedAllPartial")
                            .replace("{{ok}}", &summary.succeeded.to_string())
                            .replace("{{total}}", &summary.total.to_string())
                            .replace("{{failed}}", &summary.failed.to_string()),
                        cx,
                    ),
                    Some((Err(error), _)) => status::notice(locale::app_error(error), false, cx),
                }
            });
            let (_, presence) = match timed_or_result {
                Some(result) => result,
                None => worker.await,
            };
            _ = owner.update(cx, |view, cx| {
                view.workspace_refresh.remove(&workspace);
                view.apply_refresh_presence(&workspace, presence, cx);
                if let Some(ws) = view.catalog.workspaces.iter().find(|ws| ws.id == workspace) {
                    for repo in &ws.repos {
                        if let Some(session) = view.sessions.get(&repo.id) {
                            session.update(cx, |view, cx| view.workspace_refreshed(cx));
                        }
                    }
                }
            });
        })
        .detach();
    }
    fn apply_refresh_presence(
        &mut self,
        workspace: &str,
        presence: Vec<(String, String, RepoStatus)>,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self
            .catalog
            .workspaces
            .iter()
            .position(|ws| ws.id == workspace)
        else {
            return;
        };
        let repos = &mut self.catalog.workspaces[index].repos;
        let mut changed = false;
        for (id, path, status) in presence {
            if let Some(repo) = repos
                .iter_mut()
                .find(|repo| repo.id == id && repo.path == path)
                && repo.status != status
            {
                repo.status = status;
                changed = true;
            }
        }
        if !changed || self.workspace != Some(index) || self.opening.is_some() {
            return;
        }
        if !self
            .active
            .is_some_and(|i| repos[i].status == RepoStatus::Active)
        {
            let next = data::restored_repo(repos, None);
            self.deactivate(cx);
            if let Some(next) = next {
                let id = self.catalog.workspaces[index].repos[next].id.clone();
                self.select_repo(next, cx);
                self.tabs.reveal_when_ready(id);
            } else {
                self.layout
                    .update(cx, |layout, _| layout.prefs.remember(workspace, None));
            }
        }
        cx.notify();
    }
}

fn repository_paths(
    workspace: &gitwave_core::domain::workspace::Workspace,
) -> Vec<(String, String)> {
    workspace
        .repos
        .iter()
        .map(|repo| (repo.id.clone(), repo.path.clone()))
        .collect()
}

fn probe_paths(paths: Vec<(String, String)>) -> Vec<(String, String, RepoStatus)> {
    paths
        .into_iter()
        .map(|(id, path)| {
            let status = data::repo_status(&path);
            (id, path, status)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::minutes;

    #[test]
    fn normalizes_refresh_interval_like_settings() {
        for (raw, expected) in [
            ("", 5),
            ("  ", 5),
            ("NaN", 5),
            ("inf", 5),
            ("0", 1),
            ("-3", 1),
            ("1500", 1440),
            ("7", 7),
            ("7.5", 8),
        ] {
            assert_eq!(minutes(raw), expected, "{raw:?}");
        }
    }
}
