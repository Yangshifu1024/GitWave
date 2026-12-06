//! Platform catalogs and launcher for opening a repository in desktop tools.
use std::{path::Path, time::Duration};

mod icons;
mod terminals;

pub use icons::{editor_icon, terminal_icon, ToolIcon};

/// Reveal the selected working tree in the platform's default file manager.
pub fn open_in_file_manager(path: &Path) -> Result<(), String> {
    let absolute = std::path::absolute(path).map_err(|error| error.to_string())?;
    if !absolute.is_dir() {
        return Err(format!("not a directory: {}", path.display()));
    }
    open::that_detached(absolute).map_err(|error| error.to_string())
}

/// Open a link in the platform's default browser.
pub fn open_in_browser(url: &str) -> Result<(), String> {
    open::that_detached(url).map_err(|error| error.to_string())
}

/// Discover the terminal choices available in display order.
pub fn list_terminals() -> Vec<DetectedTool> {
    terminals::list()
}

/// Discover the editor choices available in display order.
pub fn list_editors() -> Vec<DetectedTool> {
    detect_editors()
}

/// Launch a terminal rooted at the selected working tree.
pub async fn open_in_terminal(path: String, terminal_id: Option<String>) -> Result<(), String> {
    let (command, name) =
        tokio::task::spawn_blocking(move || terminals::prepare(&path, terminal_id.as_deref()))
            .await
            .map_err(|err| err.to_string())??;
    launch_external(command, &name).await
}

/// Launch the selected editor with the repository directory as its argument and cwd.
pub async fn open_in_editor(path: String, editor_id: String) -> Result<(), String> {
    let id = editor_id.clone();
    let command = tokio::task::spawn_blocking(move || editor_command(&path, &id))
        .await
        .map_err(|err| err.to_string())??;
    launch_external(command, &editor_id).await
}

/// Absolute path of `prog` if it sits in a PATH directory (std-only `which`).
#[cfg(not(target_os = "macos"))]
fn find_in_path(prog: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(prog))
        .find(|candidate| {
            #[cfg(unix)]
            {
                terminals::executable(candidate)
            }
            #[cfg(windows)]
            {
                candidate.is_file()
            }
        })
}

/// Supported editors in menu display order.
const SUPPORTED_EDITORS: [(&str, &str); 3] = [
    ("vscode", "Visual Studio Code"),
    ("zed", "Zed"),
    ("vscodium", "VSCodium"),
];

/// Stable tool identity exposed to the toolbar; launch commands stay in Rust.
#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
pub struct DetectedTool {
    pub id: String,
    pub name: String,
}

/// Well-known Windows install roots for `id`, in lookup order (pure — roots
/// are passed in so tests can pin the order without touching the environment).
#[cfg(windows)]
fn windows_exe_candidates(
    id: &str,
    local_app_data: &str,
    program_files: &str,
    program_files_x86: &str,
) -> Vec<String> {
    match id {
        "vscode" => vec![
            format!(r"{local_app_data}\Programs\Microsoft VS Code\Code.exe"),
            format!(r"{program_files}\Microsoft VS Code\Code.exe"),
            format!(r"{program_files_x86}\Microsoft VS Code\Code.exe"),
        ],
        "zed" => vec![format!(r"{local_app_data}\Programs\Zed\Zed.exe")],
        "vscodium" => vec![
            format!(r"{local_app_data}\Programs\VSCodium\VSCodium.exe"),
            format!(r"{program_files}\VSCodium\VSCodium.exe"),
        ],
        _ => Vec::new(),
    }
}

/// Where `id` is installed and the argv that opens a directory in it; `None`
/// when the editor is not installed (or the id is unknown). The repo dir is
/// appended as the final argument by the caller, which also sets it as cwd —
/// all three editors accept a folder path that way.
#[cfg(windows)]
fn editor_install_path(id: &str) -> Option<std::path::PathBuf> {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    windows_exe_candidates(
        id,
        &env("LOCALAPPDATA"),
        &env("ProgramFiles"),
        &env("ProgramFiles(x86)"),
    )
    .into_iter()
    .map(std::path::PathBuf::from)
    .find(|path| path.is_absolute() && path.is_file())
    .or_else(|| {
        let exe = match id {
            "vscode" => "code.cmd",
            "vscodium" => "codium.cmd",
            "zed" => "zed.exe",
            _ => return None,
        };
        find_in_path(exe)
    })
}

#[cfg(windows)]
fn editor_launch(id: &str) -> Option<(String, Vec<String>)> {
    editor_install_path(id).map(|path| (path.to_string_lossy().into_owned(), Vec::new()))
}

#[cfg(target_os = "macos")]
fn editor_install_path(id: &str) -> Option<std::path::PathBuf> {
    let app = match id {
        "vscode" => "Visual Studio Code",
        "zed" => "Zed",
        "vscodium" => "VSCodium",
        _ => return None,
    };
    let home = std::env::var("HOME").unwrap_or_default();
    [
        format!("/Applications/{app}.app"),
        format!("{home}/Applications/{app}.app"),
    ]
    .into_iter()
    .map(std::path::PathBuf::from)
    .find(|path| path.is_dir())
}

#[cfg(target_os = "macos")]
fn editor_launch(id: &str) -> Option<(String, Vec<String>)> {
    editor_install_path(id).map(|installed| {
        (
            "/usr/bin/open".into(),
            vec!["-a".into(), installed.to_string_lossy().into_owned()],
        )
    })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn editor_launch(id: &str) -> Option<(String, Vec<String>)> {
    let bin = match id {
        "vscode" => "code",
        "zed" => "zed",
        "vscodium" => "codium",
        _ => return None,
    };
    find_in_path(bin).map(|p| (p.to_string_lossy().into_owned(), Vec::new()))
}

/// Editors installed on this machine, in display order.
fn detect_editors() -> Vec<DetectedTool> {
    SUPPORTED_EDITORS
        .iter()
        .filter(|(id, _)| editor_launch(id).is_some())
        .map(|(id, name)| DetectedTool {
            id: (*id).to_string(),
            name: (*name).to_string(),
        })
        .collect()
}

fn editor_command(path: &str, editor_id: &str) -> Result<std::process::Command, String> {
    let dir = std::path::absolute(path).map_err(|err| err.to_string())?;
    if !dir.is_dir() {
        return Err(format!("not a directory: {path}"));
    }
    let (prog, args) =
        editor_launch(editor_id).ok_or_else(|| format!("editor not found: {editor_id}"))?;
    let mut cmd = std::process::Command::new(&prog);
    cmd.args(args).arg(&dir).current_dir(&dir);
    #[cfg(windows)]
    if std::path::Path::new(&prog)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd"))
    {
        use std::os::windows::process::CommandExt;
        // pushd maps UNC shares to a drive for cmd.exe. Keep both filesystem
        // paths outside the command text, including spaces and metacharacters.
        let root = std::env::var_os("SystemRoot").ok_or("missing SystemRoot")?;
        cmd = std::process::Command::new(std::path::Path::new(&root).join(r"System32\cmd.exe"));
        cmd.current_dir(root)
            .args(["/d", "/e:on", "/v:off", "/c"])
            .raw_arg(r#"pushd "%GITWAVE_REPO_DIR%" && "%GITWAVE_EDITOR_SHIM%" ."#)
            .env("GITWAVE_REPO_DIR", &dir)
            .env("GITWAVE_EDITOR_SHIM", prog)
            .creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Ok(cmd)
}

/// Wait for the launch acknowledgement from short-lived OS relays. Other
/// tools may own a GUI for hours: catch immediate errors, then reap in the background.
async fn launch_external(cmd: std::process::Command, name: &str) -> Result<(), String> {
    #[cfg(unix)]
    let cmd = {
        use std::os::unix::process::CommandExt;
        let mut cmd = cmd;
        cmd.process_group(0);
        cmd
    };
    let relay = cmd.get_program() == "/usr/bin/open"
        || (cfg!(windows)
            && std::path::Path::new(cmd.get_program())
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("wt.exe")));
    let failure = |err: std::io::Error| format!("could not open {name}: {err}");
    let mut child = tokio::process::Command::from(cmd)
        .spawn()
        .map_err(failure)?;
    let status = if relay {
        child.wait().await.map_err(failure)?
    } else {
        match tokio::time::timeout(Duration::from_millis(200), child.wait()).await {
            Ok(result) => result.map_err(failure)?,
            Err(_) => {
                tokio::spawn(async move {
                    let _ = child.wait().await;
                });
                return Ok(());
            }
        }
    };
    status
        .success()
        .then_some(())
        .ok_or_else(|| format!("could not open {name}: {status}"))
}

#[cfg(test)]
mod tests {
    use super::{detect_editors, editor_launch, open_in_file_manager, SUPPORTED_EDITORS};

    #[test]
    fn file_manager_rejects_missing_paths_and_files() {
        let folder = tempfile::tempdir().unwrap();
        let missing = folder.path().join("missing");
        let file = tempfile::NamedTempFile::new_in(folder.path()).unwrap();
        for path in [file.path(), &missing] {
            assert_eq!(
                open_in_file_manager(path).unwrap_err(),
                format!("not a directory: {}", path.display())
            );
        }
    }

    #[test]
    fn supported_editors_have_stable_default_order() {
        let ids: Vec<_> = SUPPORTED_EDITORS.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, ["vscode", "zed", "vscodium"]);
        assert!(SUPPORTED_EDITORS.iter().all(|(_, name)| !name.is_empty()));
    }

    #[test]
    fn unknown_editor_id_is_not_launchable() {
        assert!(editor_launch("notepad").is_none());
        assert!(editor_launch("").is_none());
    }

    #[test]
    fn detected_editors_are_a_subset_in_supported_order() {
        let detected = detect_editors();
        let order: Vec<_> = SUPPORTED_EDITORS.iter().map(|(id, _)| *id).collect();
        assert!(detected.iter().all(|e| order.contains(&e.id.as_str())));
        let detected_ids: Vec<_> = detected.iter().map(|e| e.id.as_str()).collect();
        let mut sorted = detected_ids.clone();
        sorted.sort_by_key(|id| order.iter().position(|o| o == id).unwrap());
        assert_eq!(detected_ids, sorted);
    }

    #[cfg(windows)]
    #[test]
    fn windows_exe_candidates_cover_well_known_install_roots() {
        use super::windows_exe_candidates;
        let (lad, pf, pfx86) = (
            r"C:\Users\u\AppData\Local",
            r"C:\Program Files",
            r"C:\Program Files (x86)",
        );
        assert_eq!(
            windows_exe_candidates("vscode", lad, pf, pfx86),
            vec![
                format!(r"{lad}\Programs\Microsoft VS Code\Code.exe"),
                format!(r"{pf}\Microsoft VS Code\Code.exe"),
                format!(r"{pfx86}\Microsoft VS Code\Code.exe"),
            ]
        );
        assert_eq!(
            windows_exe_candidates("zed", lad, pf, pfx86),
            vec![format!(r"{lad}\Programs\Zed\Zed.exe")]
        );
        assert_eq!(
            windows_exe_candidates("vscodium", lad, pf, pfx86),
            vec![
                format!(r"{lad}\Programs\VSCodium\VSCodium.exe"),
                format!(r"{pf}\VSCodium\VSCodium.exe"),
            ]
        );
        assert!(windows_exe_candidates("notepad", lad, pf, pfx86).is_empty());
    }
}
