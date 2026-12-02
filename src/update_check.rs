//! Release checks and their shared state across Settings sessions.
#[cfg(target_os = "linux")]
use crate::appimage_update as native_update;
#[cfg(target_os = "macos")]
use crate::macos_update as native_update;
#[cfg(target_os = "windows")]
use crate::windows_update as native_update;
use crate::{Workbench, about, locale, native_runtime, ui};
use anyhow::{Context as _, Result, ensure};
use gitwave_core::{
    application::AppContext,
    domain::error::AppError,
    infrastructure::{external_tools, persistence::AppSettingsRepository},
};
use gpui_kit::{component::WindowExt, prelude::*, *};
use semver::Version;
use std::{cell::Cell, time::Duration};

pub(crate) const RELEASES: &str = "https://github.com/Yangshifu1024/GitWave/releases";
const MAX_NOTES_BYTES: usize = 16 * 1024;
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const AUTO_UPDATE: &str = "auto_update";
const STARTUP_DELAY: Duration = Duration::from_secs(3);

actions!(update_check, [Check]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Channel {
    Preview,
    Stable,
}

#[derive(Default)]
pub(crate) enum Status {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Release),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Release {
    pub version: Version,
    notes: Option<String>,
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    native_update: Option<native_update::Update>,
}

pub(crate) struct State {
    core: AppContext,
    pub auto_update: bool,
    saved_auto_update: bool,
    pub preference_error: Option<AppError>,
    preference_write: Option<Task<()>>,
    pub status: Status,
    prompt_pending: bool,
    channel: Option<Channel>,
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    native_install: NativeInstall,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
type InstalledUpdate = std::path::PathBuf;
#[cfg(target_os = "windows")]
type InstalledUpdate = native_update::StagedUpdate;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
#[derive(Default)]
enum NativeInstall {
    #[default]
    Idle,
    Installing,
    Installed(InstalledUpdate),
    Failed(String),
}

pub(crate) fn from_menu(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let updates = owner.read(cx).updates.clone();
    Workbench::open_settings(owner, window, cx);
    updates.update(cx, State::check);
}

pub(crate) fn import_if_absent(
    settings: &gitwave_core::infrastructure::persistence::SqliteAppSettingsRepo,
    prefs: &crate::preferences::Preferences,
) -> gitwave_core::domain::error::Result<()> {
    let Some(value) = prefs.appearance("gitwave-auto-update") else {
        return Ok(());
    };
    if settings.get(AUTO_UPDATE)?.is_some() {
        return Ok(());
    }
    settings.set(AUTO_UPDATE, value)
}

impl State {
    pub(crate) fn new(core: AppContext, channel: Option<Channel>, cx: &mut Context<Self>) -> Self {
        let preference = core
            .app_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(AUTO_UPDATE);
        let auto_update =
            preference.as_ref().ok().and_then(|value| value.as_deref()) != Some("false");
        // The stored preference is sampled once per launch.
        if auto_update {
            let timer = cx.background_executor().timer(STARTUP_DELAY);
            cx.spawn(async move |state, cx| {
                timer.await;
                _ = state.update(cx, |state, cx| {
                    if matches!(state.status, Status::Idle) {
                        state.start_check(true, cx);
                    }
                });
            })
            .detach();
        }
        Self {
            core,
            auto_update,
            saved_auto_update: auto_update,
            preference_error: preference.err(),
            preference_write: None,
            status: Status::Idle,
            prompt_pending: false,
            channel,
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            native_install: NativeInstall::Idle,
        }
    }

    pub(crate) fn set_auto_update(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.auto_update = enabled;
        self.preference_error = None;
        self.save_auto_update(cx);
        cx.notify();
    }

    pub(crate) fn saving_preference(&self) -> bool {
        self.preference_write.is_some()
    }

    fn save_auto_update(&mut self, cx: &mut Context<Self>) {
        if self.preference_write.is_some() || self.auto_update == self.saved_auto_update {
            return;
        }
        let enabled = self.auto_update;
        let core = self.core.clone();
        let write = cx.background_executor().spawn(async move {
            core.app_settings
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .set(AUTO_UPDATE, if enabled { "true" } else { "false" })
        });
        self.preference_write = Some(cx.spawn(async move |state, cx| {
            let result = write.await;
            _ = state.update(cx, |state, cx| {
                state.preference_write = None;
                match result {
                    Ok(()) => state.saved_auto_update = enabled,
                    Err(error) if state.auto_update == enabled => {
                        state.auto_update = state.saved_auto_update;
                        state.preference_error = Some(error);
                    }
                    Err(_) => {}
                }
                state.save_auto_update(cx);
                cx.notify();
            });
        }));
    }

    pub(crate) fn check(&mut self, cx: &mut Context<Self>) {
        if matches!(self.status, Status::Checking) {
            return;
        }
        self.prompt_pending = false;
        self.status = Status::Checking;
        cx.notify();
        self.start_check(false, cx);
    }

    fn start_check(&self, silent: bool, cx: &mut Context<Self>) {
        let channel = self.channel;
        cx.spawn(async move |state, cx| {
            let result = match native_runtime::runtime() {
                Ok(runtime) => match runtime.spawn(check_release(channel)).await {
                    Ok(result) => result,
                    Err(error) => Err(error.into()),
                },
                Err(error) => Err(anyhow::anyhow!("{error}")),
            };
            _ = state.update(cx, |state, cx| {
                if silent {
                    // A manual check owns the visible state once it starts.
                    if let (Status::Idle, Ok(Some(release))) = (&state.status, result) {
                        state.status = Status::Available(release);
                        state.prompt_pending = true;
                        cx.notify();
                    }
                    return;
                }
                state.prompt_pending = matches!(result, Ok(Some(_)));
                state.status = match result {
                    Ok(Some(release)) => Status::Available(release),
                    Ok(None) => Status::Current,
                    Err(error) => Status::Failed(error.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }
}

pub(crate) fn present_pending(updates: &Entity<State>, window: &mut Window, cx: &mut App) {
    if updates.read(cx).prompt_pending {
        present_available(updates, window, cx);
    }
}

pub(crate) fn present_available(updates: &Entity<State>, window: &mut Window, cx: &mut App) {
    let Status::Available(release) = &updates.read(cx).status else {
        return;
    };
    let release = release.clone();
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    let install_target = updates
        .read(cx)
        .channel
        .and_then(native_update::running_path);
    updates.update(cx, |state, _| state.prompt_pending = false);
    let later_focus = cx.focus_handle();
    let view = cx.new(|_cx| {
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        _cx.observe(updates, |_, _, cx| cx.notify()).detach();
        UpdatePrompt {
            release,
            later_focus: later_focus.clone(),
            opening_link: false,
            link_error: None,
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            updates: updates.clone(),
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            install_target,
        }
    });
    let first = Cell::new(true);
    ui::open_dialog(window, cx, move |dialog, window, cx| {
        if first.replace(false) {
            later_focus.focus(window, cx);
        }
        ui::dialog_surface(
            cx,
            dialog
                .on_ok(|_, _, cx| {
                    cx.propagate();
                    false
                })
                .overlay_closable(true),
            window,
            locale::updater("title.available"),
            0.9,
            480.,
            view.clone(),
        )
    });
}

struct UpdatePrompt {
    release: Release,
    later_focus: FocusHandle,
    opening_link: bool,
    link_error: Option<String>,
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    updates: Entity<State>,
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    install_target: Option<std::path::PathBuf>,
}

impl UpdatePrompt {
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    fn install_update(&mut self, cx: &mut Context<Self>) {
        let (Some(update), Some(path)) = (
            self.release.native_update.clone(),
            self.install_target.clone(),
        ) else {
            return;
        };
        self.link_error = None;
        let version = self.release.version.clone();
        self.updates.update(cx, |state, cx| {
            if matches!(
                state.native_install,
                NativeInstall::Installing | NativeInstall::Installed(_)
            ) {
                return;
            }
            state.native_install = NativeInstall::Installing;
            cx.notify();
            cx.spawn(async move |state, cx| {
                let result = match native_runtime::runtime() {
                    Ok(runtime) => match runtime.spawn(update.install(version, path)).await {
                        Ok(result) => result,
                        Err(error) => Err(error.into()),
                    },
                    Err(error) => Err(anyhow::anyhow!("{error}")),
                };
                _ = state.update(cx, |state, cx| {
                    state.native_install = match result {
                        Ok(path) => NativeInstall::Installed(path),
                        Err(error) => NativeInstall::Failed(format!("{error:#}")),
                    };
                    cx.notify();
                });
            })
            .detach();
        });
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn restart_after_update(&mut self, cx: &mut Context<Self>) {
        if let NativeInstall::Installed(path) = &self.updates.read(cx).native_install {
            let path = path.clone();
            cx.set_restart_path(path);
            cx.restart();
        }
    }

    #[cfg(target_os = "windows")]
    fn restart_after_update(&mut self, cx: &mut Context<Self>) {
        self.updates.update(cx, |state, cx| {
            let previous = std::mem::take(&mut state.native_install);
            let NativeInstall::Installed(installer) = previous else {
                state.native_install = previous;
                return;
            };
            state.native_install = NativeInstall::Installing;
            cx.notify();
            let launch = cx
                .background_executor()
                .spawn(async move { installer.launch_after_exit() });
            cx.spawn(async move |state, cx| {
                let result = launch.await;
                _ = state.update(cx, |state, cx| match result {
                    Ok(()) => cx.quit(),
                    Err(error) => {
                        state.native_install = NativeInstall::Failed(format!("{error:#}"));
                        cx.notify();
                    }
                });
            })
            .detach();
        });
    }

    fn primary_action(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let text = locale::updater;
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        {
            let install = &self.updates.read(cx).native_install;
            if matches!(install, NativeInstall::Installed(_)) {
                return ui::primary(
                    cx,
                    ui::button(
                        cx,
                        text("actions.restartNow"),
                        true,
                        cx.listener(|view, _, _, cx| view.restart_after_update(cx)),
                    ),
                );
            }
            if self.install_target.is_some() && self.release.native_update.is_some() {
                let installing = matches!(install, NativeInstall::Installing);
                let label = if installing {
                    text("downloadingAria")
                } else if matches!(install, NativeInstall::Failed(_)) {
                    text("actions.tryAgain")
                } else {
                    text("actions.downloadInstall")
                };
                return ui::primary(
                    cx,
                    ui::button(
                        cx,
                        label,
                        !installing,
                        cx.listener(|view, _, _, cx| view.install_update(cx)),
                    ),
                );
            }
        }
        ui::primary(
            cx,
            ui::button(
                cx,
                text("actions.openReleases"),
                !self.opening_link,
                cx.listener(|view, _, _, cx| view.open_link(false, cx)),
            ),
        )
    }

    fn open_link(&mut self, release_notes: bool, cx: &mut Context<Self>) {
        if self.opening_link {
            return;
        }
        self.opening_link = true;
        self.link_error = None;
        cx.notify();
        let url = if release_notes {
            format!("{RELEASES}/tag/v{}", self.release.version)
        } else {
            format!("{RELEASES}/latest")
        };
        let launch = cx
            .background_executor()
            .spawn(async move { external_tools::open_in_browser(&url) });
        cx.spawn(async move |view, cx| {
            let result = launch.await;
            _ = view.update(cx, |view, cx| {
                view.opening_link = false;
                view.link_error = result.err();
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for UpdatePrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = locale::updater;
        let current = about::version_label().trim_start_matches('v');
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        let install_feedback = match &self.updates.read(cx).native_install {
            NativeInstall::Installed(_) => Some(text("restartToApply").to_owned()),
            NativeInstall::Failed(error) => Some(error.clone()),
            _ => None,
        };
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        let install_feedback = None::<String>;
        #[cfg(target_os = "linux")]
        let show_package_note = self.install_target.is_none();
        #[cfg(not(target_os = "linux"))]
        let show_package_note = false;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(format!(
                "GitWave v{}{}",
                self.release.version,
                text("availableSuffix")
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(0x68686d))
                    .child(text("runningVersion").replace("{{version}}", current)),
            )
            .child(div().flex().child(ui::button(
                cx,
                text("viewReleaseNotes"),
                !self.opening_link,
                cx.listener(|view, _, _, cx| view.open_link(true, cx)),
            )))
            .when_some(self.release.notes.clone(), |body, notes| {
                body.child(div().text_xs().child(text("notesTitle"))).child(
                    div()
                        .id("update-release-notes")
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .rounded_md()
                        .bg(rgb(0xe7e7e9))
                        .px_2()
                        .py_1()
                        .text_xs()
                        .child(notes),
                )
            })
            .when(show_package_note, |body| {
                body.child(div().text_xs().child(text("manualDownloadNote")))
            })
            .when_some(self.link_error.clone(), |body, error| {
                body.child(
                    div()
                        .id("update-release-link-error")
                        .role(Role::Alert)
                        .child(error),
                )
            })
            .when_some(install_feedback, |body, message| {
                body.child(
                    div()
                        .id("update-install-status")
                        .role(Role::Alert)
                        .child(message),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        ui::button(cx, text("actions.later"), true, |_, window, cx| {
                            window.close_dialog(cx)
                        })
                        .track_focus(&self.later_focus),
                    )
                    .child(self.primary_action(cx)),
            )
    }
}

async fn check_release(channel: Option<Channel>) -> Result<Option<Release>> {
    let config = about::release_config();
    let endpoint = config["updater"]["endpoints"][0]
        .as_str()
        .context("Missing release manifest URL")?;
    let installed = Version::parse(config["version"].as_str().context("Missing app version")?)?;
    let builder = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(15));
    let mut response = gitwave_core::infrastructure::proxy::snapshot()
        .configure_http(builder)
        .build()?
        .get(endpoint)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(reqwest::Error::without_url)?;
    ensure!(
        response.status().is_success(),
        "Unexpected release status {}",
        response.status()
    );
    if response.status() == reqwest::StatusCode::NO_CONTENT {
        return Ok(None);
    }
    let mut manifest = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(reqwest::Error::without_url)?
    {
        ensure!(
            chunk.len() <= MAX_MANIFEST_BYTES - manifest.len(),
            "Release manifest is too large"
        );
        manifest.extend_from_slice(&chunk);
    }
    compare_manifest(&manifest, &installed, channel)
}

fn compare_manifest(
    manifest: &[u8],
    installed: &Version,
    _channel: Option<Channel>,
) -> Result<Option<Release>> {
    let manifest: serde_json::Value = serde_json::from_slice(manifest)?;
    let version = manifest["version"]
        .as_str()
        .context("Missing release version")?;
    let available = Version::parse(version.strip_prefix('v').unwrap_or(version))?;
    if !available.cmp_precedence(installed).is_gt() {
        return Ok(None);
    }
    let notes = manifest["notes"]
        .as_str()
        .map(str::trim)
        .filter(|notes| !notes.is_empty())
        .map(|notes| notes[..notes.floor_char_boundary(MAX_NOTES_BYTES)].to_owned());
    Ok(Some(Release {
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        native_update: _channel.and_then(|channel| {
            native_update::Update::from_manifest(&manifest, &available, channel)
        }),
        version: available,
        notes,
    }))
}

#[cfg(test)]
mod tests {
    use super::{MAX_NOTES_BYTES, Version, compare_manifest};

    #[test]
    fn compares_release_versions_and_ignores_build_metadata() {
        let installed = Version::parse("0.12.2").unwrap();
        for version in ["0.12.1", "0.12.2", "0.12.2+build2", "0.12.2-rc.1"] {
            let fixture = format!(r#"{{"version":"{version}"}}"#);
            assert_eq!(
                compare_manifest(fixture.as_bytes(), &installed, None).unwrap(),
                None
            );
        }
        assert_eq!(
            compare_manifest(
                br#"{"version":"v0.12.3","url":"https://example.invalid"}"#,
                &installed,
                None,
            )
            .unwrap(),
            Some(super::Release {
                version: Version::parse("0.12.3").unwrap(),
                notes: None,
                #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
                native_update: None,
            })
        );
    }

    #[test]
    fn rejects_missing_and_malformed_release_versions() {
        let installed = Version::parse("0.12.2").unwrap();
        for manifest in [
            b"{}" as &[u8],
            br#"{"version":"latest"}"#,
            br#"{"version":12}"#,
        ] {
            assert!(compare_manifest(manifest, &installed, None).is_err());
        }
    }

    #[test]
    fn caps_release_notes_on_a_utf8_boundary() {
        let installed = Version::parse("0.12.2").unwrap();
        let notes = "界".repeat(MAX_NOTES_BYTES);
        let manifest = serde_json::json!({ "version": "0.12.3", "notes": notes }).to_string();
        let release = compare_manifest(manifest.as_bytes(), &installed, None)
            .unwrap()
            .unwrap();
        let notes = release.notes.unwrap();
        assert_eq!(
            notes.len(),
            MAX_NOTES_BYTES / '界'.len_utf8() * '界'.len_utf8()
        );
        assert!(notes.chars().all(|character| character == '界'));
    }
}
