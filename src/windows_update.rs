use crate::{signed_update::SignedUpdate, update_check::Channel};
use anyhow::{Context as _, Result, ensure};
use semver::Version;
use std::{
    env,
    fs::{File, OpenOptions},
    io::{Read as _, Seek as _, SeekFrom},
    os::windows::process::CommandExt as _,
    path::PathBuf,
    process::Command,
};

const MAX_INSTALLER_BYTES: u64 = 256 * 1024 * 1024;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const INSTALL_AFTER_EXIT: &str = r#"
$ErrorActionPreference = 'Stop'
$app = Get-Process -Id ([int]$env:GITWAVE_UPDATE_PID) -ErrorAction SilentlyContinue
$installer = $env:GITWAVE_UPDATE_INSTALLER
$original = $env:GITWAVE_UPDATE_ORIGINAL
Remove-Item Env:GITWAVE_UPDATE_PID, Env:GITWAVE_UPDATE_INSTALLER, Env:GITWAVE_UPDATE_ORIGINAL
try {
    if ($app -and -not $app.WaitForExit(30000)) { exit 1 }
    $result = Start-Process -FilePath $installer -ArgumentList '/S', '/R' -PassThru
    $result.WaitForExit()
    if ($result.ExitCode -ne 0) { throw "NSIS exited with $($result.ExitCode)" }
    exit 0
} catch {
    if (Test-Path -LiteralPath $original -PathType Leaf) {
        Start-Process -FilePath $original
    }
    exit 1
} finally {
    Remove-Item -LiteralPath (Split-Path -Parent $installer) -Recurse -Force
}
"#;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Update(SignedUpdate);

pub(crate) struct StagedUpdate {
    directory: tempfile::TempDir,
    installer: PathBuf,
    original: PathBuf,
}

impl Update {
    pub(crate) fn from_manifest(
        manifest: &serde_json::Value,
        version: &Version,
        channel: Channel,
    ) -> Option<Self> {
        if env::consts::ARCH != "x86_64" {
            return None;
        }
        let (target, name) = match channel {
            Channel::Preview => (
                "gpui-windows-x86_64",
                format!("GitWave-GPUI-Preview-{version}-windows-x64-setup.exe"),
            ),
            Channel::Stable => ("windows-x86_64", format!("GitWave_{version}_x64-setup.exe")),
        };
        SignedUpdate::from_manifest(manifest, version, target, name).map(Self)
    }

    pub(crate) async fn install(self, version: Version, original: PathBuf) -> Result<StagedUpdate> {
        let directory = tempfile::Builder::new()
            .prefix("gitwave-nsis-update-")
            .tempdir()?;
        let installer = directory.path().join("GitWave Update.exe");
        let mut staged = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&installer)?;
        let client = SignedUpdate::client()?;
        self.0
            .download(&client, &mut staged, MAX_INSTALLER_BYTES)
            .await?;
        self.0
            .verify(&mut staged, SignedUpdate::public_key()?, &version)?;
        check_installer_header(&mut staged)?;
        staged.sync_all()?;
        Ok(StagedUpdate {
            directory,
            installer,
            original,
        })
    }
}

impl StagedUpdate {
    pub(crate) fn launch_after_exit(self) -> Result<()> {
        let system_root = env::var_os("SystemRoot").context("Locate Windows system tools")?;
        let powershell =
            PathBuf::from(system_root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
        Command::new(powershell)
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                INSTALL_AFTER_EXIT,
            ])
            .env("GITWAVE_UPDATE_PID", std::process::id().to_string())
            .env("GITWAVE_UPDATE_INSTALLER", &self.installer)
            .env("GITWAVE_UPDATE_ORIGINAL", &self.original)
            .spawn()
            .context("Schedule the verified Windows installer")?;
        // The installer process owns the directory once it has been started.
        let _ = self.directory.keep();
        Ok(())
    }
}

pub(crate) fn running_path(channel: Channel) -> Option<PathBuf> {
    let executable = env::current_exe().ok()?;
    let name = match channel {
        Channel::Preview => "gitwave-gpui.exe",
        Channel::Stable => "gitwave.exe",
    };
    if executable.file_name()? != name || !executable.with_file_name("uninstall.exe").is_file() {
        return None;
    }
    Some(executable)
}

fn check_installer_header(file: &mut File) -> Result<()> {
    let mut dos_header = [0; 64];
    file.rewind()?;
    file.read_exact(&mut dos_header)?;
    ensure!(&dos_header[..2] == b"MZ", "Expected a Windows installer");
    let pe_offset = u32::from_le_bytes(dos_header[60..64].try_into()?) as u64;
    file.seek(SeekFrom::Start(pe_offset))?;
    let mut pe_header = [0; 6];
    file.read_exact(&mut pe_header)?;
    ensure!(
        &pe_header[..4] == b"PE\0\0" && matches!(&pe_header[4..6], [0x4c, 0x01] | [0x64, 0x86]),
        "Expected an x86 or x64 Windows installer"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn selects_nsis_installers_by_channel_and_filename() {
        let version = Version::new(0, 12, 3);
        let url = format!(
            "{}/download/v{version}/GitWave-GPUI-Preview-{version}-windows-x64-setup.exe",
            crate::update_check::RELEASES
        );
        let entry = serde_json::json!({"url": url, "signature": "fixture"});
        let mut manifest = serde_json::json!({"platforms": {"windows-x86_64": entry.clone()}});
        assert!(Update::from_manifest(&manifest, &version, Channel::Preview).is_none());
        assert!(Update::from_manifest(&manifest, &version, Channel::Stable).is_none());
        manifest["platforms"]["gpui-windows-x86_64"] = entry;
        assert_eq!(
            Update::from_manifest(&manifest, &version, Channel::Preview).is_some(),
            env::consts::ARCH == "x86_64"
        );
        let stable_url = format!(
            "{}/download/v{version}/GitWave_{version}_x64-setup.exe",
            crate::update_check::RELEASES
        );
        manifest["platforms"]["windows-x86_64"] =
            serde_json::json!({"url": stable_url, "signature": "fixture"});
        assert_eq!(
            Update::from_manifest(&manifest, &version, Channel::Stable).is_some(),
            env::consts::ARCH == "x86_64"
        );
    }

    #[test]
    fn checks_the_nsis_stub_header() {
        let mut file = tempfile::tempfile().unwrap();
        let mut header = [0; 70];
        header[..2].copy_from_slice(b"MZ");
        header[60..64].copy_from_slice(&64_u32.to_le_bytes());
        header[64..].copy_from_slice(b"PE\0\0\x4c\x01");
        file.write_all(&header).unwrap();
        assert!(check_installer_header(&mut file).is_ok());
        file.seek(SeekFrom::Start(68)).unwrap();
        file.write_all(b"\0\0").unwrap();
        assert!(check_installer_header(&mut file).is_err());
    }
}
