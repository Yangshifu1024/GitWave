use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use std::{
    env,
    fs::{self, Metadata},
    io::{Read as _, Seek as _, Write as _},
    os::unix::fs::{MetadataExt as _, PermissionsExt as _},
    path::{Path, PathBuf},
    time::Duration,
};

const MAX_APPIMAGE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Update {
    name: String,
    url: String,
    signature: String,
}

impl Update {
    pub(crate) fn from_manifest(manifest: &serde_json::Value, version: &Version) -> Option<Self> {
        let arch = env::consts::ARCH;
        let entry = &manifest["platforms"][format!("gpui-linux-{arch}")];
        let name = format!("GitWave-GPUI-Preview-{version}-gpui1-{arch}.AppImage");
        let url = format!(
            "{}/download/v{version}/{name}",
            super::update_check::RELEASES
        );
        let signature = entry["signature"].as_str()?;
        if entry["url"].as_str()? != url || signature.is_empty() || signature.len() > 8192 {
            return None;
        }
        Some(Self {
            name,
            url,
            signature: signature.to_owned(),
        })
    }

    pub(crate) async fn install(self, version: Version, destination: PathBuf) -> Result<PathBuf> {
        let key = crate::about::release_config()["plugins"]["updater"]["pubkey"]
            .as_str()
            .context("Missing GitWave release verification key")?;
        let client = reqwest::Client::builder()
            .https_only(true)
            .timeout(Duration::from_secs(180))
            .build()?;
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
        let mut response = client
            .get(&self.url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(reqwest::Error::without_url)?;
        let mut size = 0;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(reqwest::Error::without_url)?
        {
            size += chunk.len() as u64;
            ensure!(size <= MAX_APPIMAGE_BYTES, "AppImage update is too large");
            staged.write_all(&chunk)?;
        }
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
        let public_key = PublicKey::decode(&decode(key)?)?;
        let signature = Signature::decode(&decode(&self.signature)?)?;
        verify_release(
            staged.as_file_mut(),
            &public_key,
            &signature,
            &self.name,
            version,
        )?;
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

fn verify_release(
    image: &mut fs::File,
    public_key: &PublicKey,
    signature: &Signature,
    name: &str,
    version: &Version,
) -> Result<()> {
    let mut verifier = public_key.verify_stream(signature)?;
    let mut buffer = [0; 32 * 1024];
    image.rewind()?;
    loop {
        let count = image.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        verifier.update(&buffer[..count]);
    }
    verifier
        .finalize()
        .context("Invalid GitWave release signature")?;
    let comment = signature.trusted_comment();
    ensure!(
        comment_field(comment, "file:") == Some(name),
        "Signed file name does not match the AppImage update"
    );
    ensure!(
        comment_field(comment, "version:")
            .and_then(|value| Version::parse(value).ok())
            .as_ref()
            == Some(version),
        "Signed version does not match the AppImage update"
    );
    Ok(())
}

fn decode(value: &str) -> Result<String> {
    Ok(String::from_utf8(STANDARD.decode(value.trim())?)?)
}

fn comment_field<'a>(comment: &'a str, prefix: &str) -> Option<&'a str> {
    let mut fields = comment
        .split('\t')
        .filter_map(|field| field.strip_prefix(prefix));
    let value = fields.next()?;
    fields.next().is_none().then_some(value)
}

pub(crate) fn running_path() -> Option<PathBuf> {
    let path = PathBuf::from(env::var_os("APPIMAGE")?);
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|extension| extension == "AppImage")
    {
        return None;
    }
    let app_dir = fs::canonicalize(PathBuf::from(env::var_os("APPDIR")?)).ok()?;
    if env::current_exe().ok()? != app_dir.join("usr/bin/gitwave-gpui") {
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
        assert!(Update::from_manifest(&manifest, &version).is_none());
        let gpui = format!("gpui-linux-{arch}");
        manifest["platforms"][&gpui] = entry;
        assert_eq!(
            Update::from_manifest(&manifest, &version).unwrap().name,
            name
        );
        manifest["platforms"][&gpui]["url"] = "https://example.invalid/update.AppImage".into();
        assert!(Update::from_manifest(&manifest, &version).is_none());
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
            let update = Update {
                name: name.to_owned(),
                url: String::new(),
                signature: SIGNATURE.to_owned(),
            };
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
