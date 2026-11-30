//! Release checks and their shared state across Settings sessions.
use crate::{Workbench, about, native_runtime};
use anyhow::{Context as _, Result, ensure};
use gitwave_core::infrastructure::external_tools;
use gpui_kit::*;
use semver::Version;
use std::time::Duration;

const RELEASES: &str = "https://github.com/Yangshifu1024/GitWave/releases/latest";
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;

actions!(update_check, [Check]);

#[derive(Default)]
pub(crate) enum Status {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Version),
    Failed(String),
}

#[derive(Default)]
pub(crate) struct State {
    pub status: Status,
    pub release_link_error: Option<String>,
    pub opening_release_link: bool,
}

pub(crate) fn from_menu(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let updates = owner.read(cx).updates.clone();
    Workbench::open_settings(owner, window, cx);
    updates.update(cx, State::check);
}

impl State {
    pub(crate) fn check(&mut self, cx: &mut Context<Self>) {
        if matches!(self.status, Status::Checking) {
            return;
        }
        self.release_link_error = None;
        self.status = Status::Checking;
        cx.notify();
        cx.spawn(async move |state, cx| {
            let result = match native_runtime::runtime() {
                Ok(runtime) => match runtime.spawn(check_release()).await {
                    Ok(result) => result,
                    Err(error) => Err(error.into()),
                },
                Err(error) => Err(anyhow::anyhow!("{error}")),
            };
            _ = state.update(cx, |state, cx| {
                state.status = match result {
                    Ok(Some(version)) => Status::Available(version),
                    Ok(None) => Status::Current,
                    Err(error) => Status::Failed(error.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn open_releases(&mut self, cx: &mut Context<Self>) {
        if self.opening_release_link {
            return;
        }
        self.opening_release_link = true;
        self.release_link_error = None;
        cx.notify();
        let launch = cx
            .background_executor()
            .spawn(async { external_tools::open_in_browser(RELEASES) });
        cx.spawn(async move |state, cx| {
            let result = launch.await;
            _ = state.update(cx, |state, cx| {
                state.opening_release_link = false;
                state.release_link_error = result.err();
                cx.notify();
            });
        })
        .detach();
    }
}

async fn check_release() -> Result<Option<Version>> {
    let config = about::release_config();
    let endpoint = config["plugins"]["updater"]["endpoints"][0]
        .as_str()
        .context("Missing release manifest URL")?;
    let installed = Version::parse(config["version"].as_str().context("Missing app version")?)?;
    let mut response = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(15))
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
    compare_manifest(&manifest, &installed)
}

fn compare_manifest(manifest: &[u8], installed: &Version) -> Result<Option<Version>> {
    let manifest: serde_json::Value = serde_json::from_slice(manifest)?;
    let version = manifest["version"]
        .as_str()
        .context("Missing release version")?;
    let available = Version::parse(version.strip_prefix('v').unwrap_or(version))?;
    Ok(available
        .cmp_precedence(installed)
        .is_gt()
        .then_some(available))
}

#[cfg(test)]
mod tests {
    use super::{Version, compare_manifest};

    #[test]
    fn compares_release_versions_and_ignores_build_metadata() {
        let installed = Version::parse("0.12.2").unwrap();
        for version in ["0.12.1", "0.12.2", "0.12.2+build2", "0.12.2-rc.1"] {
            let fixture = format!(r#"{{"version":"{version}"}}"#);
            assert_eq!(
                compare_manifest(fixture.as_bytes(), &installed).unwrap(),
                None
            );
        }
        assert_eq!(
            compare_manifest(
                br#"{"version":"v0.12.3","url":"https://example.invalid"}"#,
                &installed
            )
            .unwrap(),
            Some(Version::parse("0.12.3").unwrap())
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
            assert!(compare_manifest(manifest, &installed).is_err());
        }
    }
}
