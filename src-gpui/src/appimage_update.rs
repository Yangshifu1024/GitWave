use crate::{signed_update::SignedUpdate, update_check::Channel};
use anyhow::{Context as _, Result, ensure};
use semver::Version;
use std::{
    env,
    fs::{self, Metadata},
    io::{Read as _, Seek as _},
    os::unix::fs::{MetadataExt as _, PermissionsExt as _},
    path::{Path, PathBuf},
};

const MAX_APPIMAGE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Update(SignedUpdate);

impl Update {
    pub(crate) fn from_manifest(
        manifest: &serde_json::Value,
        version: &Version,
        channel: Channel,
    ) -> Option<Self> {
        let arch = env::consts::ARCH;
        let (target, name) = match channel {
            Channel::Preview => (
                format!("gpui-linux-{arch}"),
                format!("GitWave-GPUI-Preview-{version}-gpui1-{arch}.AppImage"),
            ),
            Channel::Stable if arch == "x86_64" => (
                "linux-x86_64".to_owned(),
                format!("GitWave_{version}_amd64.AppImage"),
            ),
            Channel::Stable => return None,
        };
        SignedUpdate::from_manifest(manifest, version, &target, name).map(Self)
    }

    pub(crate) async fn install(self, version: Version, destination: PathBuf) -> Result<PathBuf> {
        let key = SignedUpdate::public_key()?;
        let client = SignedUpdate::client()?;
        self.download_and_replace(&client, key, &version, &destination)
            .await?;
        Ok(destination)
    }

    async fn download_and_replace(
        &self,
        client: &reqwest::Client,
        key: &str,
        version: &Version,
        destination: &Path,
    ) -> Result<()> {
        let installed = executable_metadata(destination)?;
        let parent = destination.parent().context("Missing AppImage directory")?;
        let mut staged = tempfile::NamedTempFile::new_in(parent)?;
        self.0
            .download(client, staged.as_file_mut(), MAX_APPIMAGE_BYTES)
            .await?;
        self.replace_download(staged, destination, &installed, key, version)
    }

    fn replace_download(
        &self,
        mut staged: tempfile::NamedTempFile,
        destination: &Path,
        installed: &Metadata,
        key: &str,
        version: &Version,
    ) -> Result<()> {
        self.0.verify(staged.as_file_mut(), key, version)?;
        check_header(staged.as_file_mut())?;
        staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(installed.mode() & 0o777))?;
        staged.as_file().sync_all()?;
        let current = executable_metadata(destination)?;
        ensure!(
            (current.dev(), current.ino()) == (installed.dev(), installed.ino()),
            "The installed AppImage changed during the update"
        );
        staged
            .persist(destination)
            .context("Replace installed AppImage")?;
        Ok(())
    }
}

pub(crate) fn running_path(channel: Channel) -> Option<PathBuf> {
    let path = PathBuf::from(env::var_os("APPIMAGE")?);
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|extension| extension == "AppImage")
    {
        return None;
    }
    let app_dir = fs::canonicalize(PathBuf::from(env::var_os("APPDIR")?)).ok()?;
    let executable = match channel {
        Channel::Preview => "usr/bin/gitwave-gpui",
        Channel::Stable => "usr/lib/gitwave/gitwave-gpui",
    };
    if env::current_exe().ok()? != app_dir.join(executable) {
        return None;
    }
    executable_metadata(&path).ok()?;
    let mut image = fs::File::open(&path).ok()?;
    check_header(&mut image).ok()?;
    Some(path)
}

fn executable_metadata(path: &Path) -> Result<Metadata> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_file() && metadata.mode() & 0o7100 == 0o100,
        "Expected a regular, executable AppImage"
    );
    Ok(metadata)
}

fn check_header(image: &mut fs::File) -> Result<()> {
    let mut header = [0; 20];
    image.rewind()?;
    image.read_exact(&mut header)?;
    let arch = match env::consts::ARCH {
        "x86_64" => 62,
        "aarch64" => 183,
        _ => anyhow::bail!("Unsupported AppImage architecture"),
    };
    ensure!(
        &header[..6] == b"\x7fELF\x02\x01"
            && &header[8..11] == b"AI\x02"
            && u16::from_le_bytes([header[18], header[19]]) == arch,
        "Expected a Type 2 AppImage for this architecture"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signed_update::{decode, verify_release};
    use minisign_verify::{PublicKey, Signature};
    use std::io::Write as _;

    #[test]
    fn selects_only_the_matching_gpui_appimage() {
        let version = Version::new(0, 12, 3);
        let arch = env::consts::ARCH;
        let name = format!("GitWave-GPUI-Preview-{version}-gpui1-{arch}.AppImage");
        let url = format!(
            "{}/download/v{version}/{name}",
            crate::update_check::RELEASES
        );
        let entry = serde_json::json!({"url": url, "signature": "test"});
        let mut manifest = serde_json::json!({"platforms": {}});
        manifest["platforms"][format!("linux-{arch}")] = entry.clone();
        assert!(Update::from_manifest(&manifest, &version, Channel::Preview).is_none());
        assert!(Update::from_manifest(&manifest, &version, Channel::Stable).is_none());
        let gpui = format!("gpui-linux-{arch}");
        manifest["platforms"][&gpui] = entry;
        assert!(Update::from_manifest(&manifest, &version, Channel::Preview).is_some());
        let stable_url = format!(
            "{}/download/v{version}/GitWave_{version}_amd64.AppImage",
            crate::update_check::RELEASES
        );
        manifest["platforms"]["linux-x86_64"] =
            serde_json::json!({"url": stable_url, "signature": "fixture"});
        assert_eq!(
            Update::from_manifest(&manifest, &version, Channel::Stable).is_some(),
            arch == "x86_64"
        );
        manifest["platforms"][&gpui]["url"] = "https://example.invalid/update.AppImage".into();
        assert!(Update::from_manifest(&manifest, &version, Channel::Preview).is_none());
    }

    #[test]
    fn verifies_payload_name_and_version_before_installing() {
        // A synthetic ELF header signed with a disposable key using `tauri signer sign --app-version 0.12.3`.
        const KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDJBREIwNkM2MzMyNTY2QTQKUldTa1ppVXp4Z2JiS3BCeG13aDRMK1JHVVpCbEt3MHZVOXJrakI2QXlxRHZWUTlLeS83SEVoL3kK";
        const SIGNATURE: &str = concat!(
            "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTa1ppVXp4Z2JiS2k4d3BJdG1LeGRBVVVPUGdRa3NielI0ajA0clp1dUFORlpMdVU5L1pnOXZDcHd6cFRZaFhvSzBXaTZ3T3dQVVBJTmxNcDkyMXlSYWFVSEp2VGtwa0E4PQ",
            "p0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk2MTY4MjExCWZpbGU6R2l0V2F2ZS1HUFVJLVByZXZpZXctMC4xMi4zLWdwdWkxLXg4Nl82NC5BcHBJbWFnZQl2ZXJzaW9uOjAuMTIuMwpMeDVZbm42bDQ4OGNBZzVNVXdMVE4zNEZBS2JCYTgvT2FlQldGcUtMZlNyQ0Fxc0ZsV0NHM0xkZzBDc2RUY1EvcElCWjAzdTh6Mitrb0t3L2JOUFNCZz09Cg==",
        );
        const IMAGE: &[u8] = b"\x7fELF\x02\x01\x01\0AI\x02\0\0\0\0\0\x02\0\x3e\0GitWave update verification test fixture";
        let mut image = tempfile::tempfile().unwrap();
        image.write_all(IMAGE).unwrap();
        let key = PublicKey::decode(&decode(KEY).unwrap()).unwrap();
        let signature = Signature::decode(&decode(SIGNATURE).unwrap()).unwrap();
        let name = "GitWave-GPUI-Preview-0.12.3-gpui1-x86_64.AppImage";
        let version = Version::new(0, 12, 3);
        assert!(verify_release(&mut image, &key, &signature, name, &version).is_ok());
        assert!(verify_release(&mut image, &key, &signature, "other.AppImage", &version).is_err());
        assert!(
            verify_release(&mut image, &key, &signature, name, &Version::new(0, 12, 4)).is_err()
        );
        image.write_all(b"tampered").unwrap();
        assert!(verify_release(&mut image, &key, &signature, name, &version).is_err());

        #[cfg(target_arch = "x86_64")]
        {
            let directory = tempfile::tempdir().unwrap();
            let destination = directory.path().join("Installed.AppImage");
            fs::write(&destination, b"old image").unwrap();
            fs::set_permissions(&destination, fs::Permissions::from_mode(0o751)).unwrap();
            let installed = executable_metadata(&destination).unwrap();
            let url = format!(
                "{}/download/v{version}/{name}",
                crate::update_check::RELEASES
            );
            let manifest = serde_json::json!({
                "platforms": {"gpui-linux-x86_64": {"url": url, "signature": SIGNATURE}}
            });
            let update = Update::from_manifest(&manifest, &version, Channel::Preview).unwrap();
            let mut download = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
            download.write_all(b"tampered").unwrap();
            assert!(
                update
                    .replace_download(download, &destination, &installed, KEY, &version)
                    .is_err()
            );
            assert_eq!(fs::read(&destination).unwrap(), b"old image");

            let mut download = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
            download.write_all(IMAGE).unwrap();
            update
                .replace_download(download, &destination, &installed, KEY, &version)
                .unwrap();
            assert_eq!(fs::read(&destination).unwrap(), IMAGE);
            assert_eq!(
                executable_metadata(&destination).unwrap().mode() & 0o777,
                0o751
            );
        }
    }
}
