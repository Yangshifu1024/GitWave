use crate::{signed_update::SignedUpdate, update_check::Channel};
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

const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Update {
    signed: SignedUpdate,
    channel: Channel,
}

impl Update {
    pub(crate) fn from_manifest(
        manifest: &serde_json::Value,
        version: &Version,
        channel: Channel,
    ) -> Option<Self> {
        if env::consts::ARCH != "aarch64" {
            return None;
        }
        let (target, name) = match channel {
            Channel::Preview => (
                "gpui-darwin-aarch64",
                format!("GitWave-GPUI-Preview-{version}-macos-arm64.app.tar.gz"),
            ),
            Channel::Stable => (
                "darwin-aarch64",
                format!("GitWave_{version}_aarch64.app.tar.gz"),
            ),
        };
        SignedUpdate::from_manifest(manifest, version, target, name)
            .map(|signed| Self { signed, channel })
    }

    pub(crate) async fn install(self, version: Version, destination: PathBuf) -> Result<PathBuf> {
        let original = bundle_metadata(&destination, self.channel)?;
        let requirement = designated_requirement(&destination)?;
        let parent = destination
            .parent()
            .context("Missing app bundle directory")?;
        let staging =
            tempfile::tempdir_in(parent).context("Create macOS update staging directory")?;
        let mut archive = tempfile::NamedTempFile::new_in(staging.path())?;
        let client = SignedUpdate::client()?;
        self.signed
            .download(&client, archive.as_file_mut(), MAX_ARCHIVE_BYTES)
            .await?;
        self.signed
            .verify(archive.as_file_mut(), SignedUpdate::public_key()?, &version)?;

        checked(
            Command::new("/usr/bin/tar")
                .args(["-xzf"])
                .arg(archive.path())
                .arg("-C")
                .arg(staging.path()),
            "Extract signed macOS update",
        )?;
        let name = match self.channel {
            Channel::Preview => "GitWave GPUI Preview.app",
            Channel::Stable => "GitWave.app",
        };
        let candidate = staging.path().join(name);
        bundle_metadata(&candidate, self.channel)?;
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

        let current = bundle_metadata(&destination, self.channel)?;
        ensure!(
            (current.dev(), current.ino()) == (original.dev(), original.ino()),
            "The installed app changed during the update"
        );
        exchange_bundles(&candidate, &destination)?;
        Ok(destination)
    }
}

pub(crate) fn running_path(channel: Channel) -> Option<PathBuf> {
    let executable = env::current_exe().ok()?;
    let bundle = executable.ancestors().nth(3)?;
    let (_, binary) = bundle_identity(channel);
    if bundle.extension()? != "app" || executable != bundle.join("Contents/MacOS").join(binary) {
        return None;
    }
    bundle_metadata(bundle, channel).ok()?;
    Some(bundle.to_owned())
}

fn bundle_identity(channel: Channel) -> (&'static str, &'static str) {
    match channel {
        Channel::Preview => ("desktop.gitwave.work.gpui-preview", "gitwave-gpui"),
        Channel::Stable => ("desktop.gitwave.work", "gitwave"),
    }
}

fn bundle_metadata(bundle: &Path, channel: Channel) -> Result<Metadata> {
    let metadata = fs::symlink_metadata(bundle)?;
    let (identifier, binary) = bundle_identity(channel);
    ensure!(
        metadata.is_dir()
            && plist_value(bundle, "CFBundleIdentifier")? == identifier
            && plist_value(bundle, "CFBundleExecutable")? == binary,
        "Expected a GitWave bundle with identifier {identifier}"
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
    fn selects_archives_by_channel_and_bundle_name() {
        let version = Version::new(0, 12, 3);
        let url = format!(
            "{}/download/v{version}/GitWave-GPUI-Preview-{version}-macos-arm64.app.tar.gz",
            crate::update_check::RELEASES
        );
        let entry = serde_json::json!({"url": url, "signature": "fixture"});
        let mut manifest = serde_json::json!({"platforms": {"darwin-aarch64": entry.clone()}});
        assert!(Update::from_manifest(&manifest, &version, Channel::Preview).is_none());
        assert!(Update::from_manifest(&manifest, &version, Channel::Stable).is_none());
        manifest["platforms"]["gpui-darwin-aarch64"] = entry;
        assert_eq!(
            Update::from_manifest(&manifest, &version, Channel::Preview).is_some(),
            env::consts::ARCH == "aarch64"
        );
        let stable_url = format!(
            "{}/download/v{version}/GitWave_{version}_aarch64.app.tar.gz",
            crate::update_check::RELEASES
        );
        manifest["platforms"]["darwin-aarch64"] =
            serde_json::json!({"url": stable_url, "signature": "fixture"});
        assert_eq!(
            Update::from_manifest(&manifest, &version, Channel::Stable).is_some(),
            env::consts::ARCH == "aarch64"
        );
    }

    #[test]
    fn swaps_bundles_on_the_same_volume() {
        let fixture = tempfile::tempdir().unwrap();
        let installed = fixture.path().join("Installed.app");
        let candidate = fixture.path().join("GitWave GPUI Preview.app");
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
