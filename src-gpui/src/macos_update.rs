use crate::signed_update::SignedUpdate;
use anyhow::{Context as _, Result, ensure};
use semver::Version;
use std::{
    env,
    ffi::CString,
    fs::{self, Metadata},
    os::unix::fs::MetadataExt as _,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const BUNDLE_NAME: &str = "GitWave GPUI Preview.app";
const BUNDLE_ID: &str = "desktop.gitwave.work.gpui-preview";
const EXECUTABLE: &str = "Contents/MacOS/gitwave-gpui";
const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Update(SignedUpdate);

impl Update {
    pub(crate) fn from_manifest(manifest: &serde_json::Value, version: &Version) -> Option<Self> {
        if env::consts::ARCH != "aarch64" {
            return None;
        }
        let name = format!("GitWave-GPUI-Preview-{version}-macos-arm64.app.tar.gz");
        SignedUpdate::from_manifest(manifest, version, "gpui-darwin-aarch64", name).map(Self)
    }

    pub(crate) async fn install(self, version: Version, destination: PathBuf) -> Result<PathBuf> {
        let original = bundle_metadata(&destination)?;
        let requirement = designated_requirement(&destination)?;
        let parent = destination
            .parent()
            .context("Missing app bundle directory")?;
        let staging =
            tempfile::tempdir_in(parent).context("Create macOS update staging directory")?;
        let mut archive = tempfile::NamedTempFile::new_in(staging.path())?;
        let client = SignedUpdate::client()?;
        self.0
            .download(&client, archive.as_file_mut(), MAX_ARCHIVE_BYTES)
            .await?;
        self.0
            .verify(archive.as_file_mut(), SignedUpdate::public_key()?, &version)?;

        checked(
            Command::new("/usr/bin/tar")
                .args(["-xzf"])
                .arg(archive.path())
                .arg("-C")
                .arg(staging.path()),
            "Extract signed macOS update",
        )?;
        let candidate = staging.path().join(BUNDLE_NAME);
        bundle_metadata(&candidate)?;
        ensure!(
            plist_value(&candidate, "CFBundleShortVersionString")? == version.to_string(),
            "The macOS bundle version does not match the release"
        );
        checked(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict", "-R"])
                .arg(format!("={requirement}"))
                .arg(&candidate),
            "Verify the macOS update code signature",
        )?;

        let current = bundle_metadata(&destination)?;
        ensure!(
            (current.dev(), current.ino()) == (original.dev(), original.ino()),
            "The installed app changed during the update"
        );
        exchange_bundles(&candidate, &destination)?;
        Ok(destination)
    }
}

pub(crate) fn running_path() -> Option<PathBuf> {
    let executable = env::current_exe().ok()?;
    let bundle = executable.ancestors().nth(3)?;
    if bundle.extension()? != "app" || executable != bundle.join(EXECUTABLE) {
        return None;
    }
    bundle_metadata(bundle).ok()?;
    Some(bundle.to_owned())
}

fn bundle_metadata(bundle: &Path) -> Result<Metadata> {
    let metadata = fs::symlink_metadata(bundle)?;
    ensure!(
        metadata.is_dir()
            && plist_value(bundle, "CFBundleIdentifier")? == BUNDLE_ID
            && plist_value(bundle, "CFBundleExecutable")? == "gitwave-gpui",
        "Expected the GitWave GPUI Preview bundle"
    );
    Ok(metadata)
}

fn plist_value(bundle: &Path, key: &str) -> Result<String> {
    let output = checked(
        Command::new("/usr/libexec/PlistBuddy")
            .arg("-c")
            .arg(format!("Print {key}"))
            .arg(bundle.join("Contents/Info.plist")),
        "Read the bundle Info.plist",
    )?;
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn designated_requirement(bundle: &Path) -> Result<String> {
    let output = checked(
        Command::new("/usr/bin/codesign")
            .args(["-d", "-r", "-"])
            .arg(bundle),
        "Read the installed app's signing requirement",
    )?;
    let stderr = String::from_utf8(output.stderr)?;
    let stdout = String::from_utf8(output.stdout)?;
    stderr
        .lines()
        .chain(stdout.lines())
        .find_map(|line| line.strip_prefix("designated => "))
        .map(str::to_owned)
        .context("The installed app has no designated signing requirement")
}

fn checked(command: &mut Command, operation: &str) -> Result<Output> {
    let output = command.output().with_context(|| operation.to_owned())?;
    ensure!(
        output.status.success(),
        "{operation}: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(output)
}

fn exchange_bundles(candidate: &Path, installed: &Path) -> Result<()> {
    let candidate = CString::new(candidate.as_os_str().as_encoded_bytes())?;
    let installed = CString::new(installed.as_os_str().as_encoded_bytes())?;
    // Both paths are NUL-terminated and staging is on the same volume as the app.
    let result =
        unsafe { libc::renamex_np(candidate.as_ptr(), installed.as_ptr(), libc::RENAME_SWAP) };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error()).context("Atomically replace the macOS app bundle")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_preview_archives_without_selecting_the_tauri_asset() {
        let version = Version::new(0, 12, 3);
        let url = format!(
            "{}/download/v{version}/GitWave-GPUI-Preview-{version}-macos-arm64.app.tar.gz",
            crate::update_check::RELEASES
        );
        let entry = serde_json::json!({"url": url, "signature": "fixture"});
        let mut manifest = serde_json::json!({"platforms": {"darwin-aarch64": entry.clone()}});
        assert!(Update::from_manifest(&manifest, &version).is_none());
        manifest["platforms"]["gpui-darwin-aarch64"] = entry;
        assert_eq!(
            Update::from_manifest(&manifest, &version).is_some(),
            env::consts::ARCH == "aarch64"
        );
    }

    #[test]
    fn swaps_bundles_on_the_same_volume() {
        let fixture = tempfile::tempdir().unwrap();
        let installed = fixture.path().join("Installed.app");
        let candidate = fixture.path().join(BUNDLE_NAME);
        fs::create_dir(&installed).unwrap();
        fs::write(installed.join("version"), "old").unwrap();
        assert!(exchange_bundles(&candidate, &installed).is_err());
        assert_eq!(
            fs::read_to_string(installed.join("version")).unwrap(),
            "old"
        );
        fs::create_dir(&candidate).unwrap();
        fs::write(candidate.join("version"), "new").unwrap();
        exchange_bundles(&candidate, &installed).unwrap();
        assert_eq!(
            fs::read_to_string(installed.join("version")).unwrap(),
            "new"
        );
        assert_eq!(
            fs::read_to_string(candidate.join("version")).unwrap(),
            "old"
        );
    }
}
