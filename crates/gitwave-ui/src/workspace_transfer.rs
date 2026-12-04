use std::path::Path;
use std::sync::Arc;

use gitwave_core::application::{
    AppContext,
    use_cases::{import_workspace_with_repos, workspace_export_json},
};
use gitwave_core::domain::workspace::Workspace;
use gitwave_core::infrastructure::persistence::desktop_files::{
    WorkspaceExport, workspace_transfer_filename,
};
use nsh_core::element::{pick_paths, pick_save_path};
use nsh_core::file_dialog::{FileFilter, OpenDialog, SaveDialog};
use nsh_core::prelude::*;

use crate::{catalog, ui};

#[derive(Clone)]
enum Request {
    Import,
    Export { id: String, filename: String },
}

impl Request {
    fn title(&self) -> &'static str {
        match self {
            Self::Import => "Import Workspace",
            Self::Export { .. } => "Export Workspace",
        }
    }

    fn action(&self) -> &'static str {
        match self {
            Self::Import => "Import",
            Self::Export { .. } => "Export",
        }
    }

    fn description(&self) -> &'static str {
        match self {
            Self::Import => "Create a workspace from a GitWave transfer file.",
            Self::Export { .. } => "Save the workspace name and repository paths to a JSON file.",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Transfer {
    owner: Owner,
    catalog: Signal<Option<AppContext>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    request: Signal<Option<Request>>,
    browsing: Signal<bool>,
    path: Signal<String>,
    error: Signal<Option<SharedString>>,
    replacing: Signal<Option<Arc<WorkspaceExport>>>,
}

impl Transfer {
    pub(crate) fn new(
        catalog: Signal<Option<AppContext>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
    ) -> Self {
        Self {
            owner: Owner::current(),
            catalog,
            busy,
            notice,
            request: signal_with(None, SignalEquals::Never),
            browsing: signal(false),
            path: signal(String::new()),
            error: signal(None),
            replacing: signal_with(None, SignalEquals::Never),
        }
    }

    pub(crate) fn open_import(self) {
        self.open(Request::Import, String::new());
    }

    pub(crate) fn open_export(self, workspace: &Workspace) {
        let filename = workspace_transfer_filename(&workspace.name);
        self.open(
            Request::Export {
                id: workspace.id.clone(),
                filename: filename.clone(),
            },
            filename,
        );
    }

    fn open(self, request: Request, path: String) {
        if self.locked() || self.catalog.with_untracked(Option::is_none) {
            return;
        }
        self.set_path(path);
        self.request.set(Some(request));
    }

    fn close(self) {
        if !self.locked() {
            self.request.set(None);
            self.replacing.set(None);
        }
    }

    fn locked(self) -> bool {
        self.busy.get() || self.browsing.get()
    }

    fn set_path(self, path: String) {
        self.path.set(path);
        self.error.set(None);
        self.replacing.set(None);
    }

    pub(crate) fn dialogs(self, imported: impl Fn(Workspace) + Copy + 'static) -> impl IntoElement {
        dynamic(move || {
            self.request
                .get()
                .map(|request| self.dialog(request, imported))
        })
    }

    fn dialog(
        self,
        request: Request,
        imported: impl Fn(Workspace) + Copy + 'static,
    ) -> impl IntoElement {
        let title = request.title();
        let action = request.action();
        let can_submit = move || {
            !self.locked()
                && self.replacing.with(Option::is_none)
                && self.path.with(|path| !path.trim().is_empty())
        };
        crate::ui::dialog()
            .label(title)
            .on_cancel(move || self.close())
            .child(ui::dialog_body(
                view()
                    .p_4()
                    .gap_3()
                    .child(crate::ui::dialog_heading(title, move || self.close()))
                    .child(text(request.description()))
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(
                                crate::ui::dialog_input()
                                    .label(|| nsh_core::t!("workspace.transfer.file"))
                                    .placeholder(|| nsh_core::t!("workspace.transfer.file"))
                                    .value(self.path)
                                    .readonly(move || self.locked())
                                    .flex_1()
                                    .on_change(move |value: &str| self.set_path(value.to_owned()))
                                    .on_submit(move |_: &str| self.submit(imported)),
                            )
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("common.browse")))
                                    .disabled(move || self.locked())
                                    .on_press(move || self.browse(&request)),
                            ),
                    )
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(dynamic(move || {
                        self.replacing.with(|destination| {
                            destination.as_ref().map(|destination| {
                                ui::confirm(
                                    format!(
                                        "Replace the existing file at {}?",
                                        destination.destination().display()
                                    ),
                                    "Replace",
                                    true,
                                    move || self.replace(),
                                    move || self.replacing.set(None),
                                )
                            })
                        })
                    }))
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("common.close")))
                                    .disabled(move || self.locked())
                                    .on_press(move || self.close()),
                            )
                            .child(
                                crate::ui::dialog_primary()
                                    .child(text(action))
                                    .disabled(move || !can_submit())
                                    .on_press(move || self.submit(imported)),
                            ),
                    ),
                570.0,
            ))
    }

    fn browse(self, request: &Request) {
        if self.locked() {
            return;
        }
        let filter = FileFilter::new("GitWave workspace transfer", ["json"]);
        self.browsing.set(true);
        let request = request.clone();
        ui::spawn_for(self.owner, async move {
            let result = match request {
                Request::Import => {
                    pick_paths(OpenDialog::files().title("Import Workspace").filter(filter))
                        .await
                        .map(|paths| paths.and_then(|paths| paths.into_iter().next()))
                }
                Request::Export { filename, .. } => {
                    pick_save_path(
                        SaveDialog::new()
                            .title("Export Workspace")
                            .file_name(filename)
                            .filter(filter),
                    )
                    .await
                }
            };
            self.browsing.set(false);
            match result {
                Ok(Some(path)) => match path.into_os_string().into_string() {
                    Ok(path) => self.set_path(path),
                    Err(_) => self
                        .error
                        .set(Some(nsh_core::t!("ssh.add.invalidPath").into())),
                },
                Ok(None) => {}
                Err(error) => self.error.set(Some(error.into())),
            }
        });
    }

    fn submit(self, imported: impl Fn(Workspace) + 'static) {
        if self.locked() || self.replacing.with_untracked(Option::is_some) {
            return;
        }
        let Some((context, request)) = self
            .catalog
            .get_untracked()
            .zip(self.request.get_untracked())
        else {
            return;
        };
        let path = self.path.get_untracked();
        let path = path.trim().to_owned();
        if path.is_empty() {
            return;
        }
        self.error.set(None);
        self.busy.set(true);
        ui::spawn_for(self.owner, async move {
            match request {
                Request::Import => {
                    let result =
                        blocking(move || import_workspace_with_repos(&context, &path, None)).await;
                    self.busy.set(false);
                    match result {
                        Ok(Ok(workspace)) => {
                            let notice = format!("Imported workspace {}", workspace.name);
                            imported(workspace);
                            self.notice.set(notice.into());
                            self.close();
                        }
                        Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                        Err(error) => self.error.set(Some(error.to_string().into())),
                    }
                }
                Request::Export { id, .. } => {
                    let result = blocking(move || prepare_export(&path).map(Arc::new)).await;
                    match result {
                        Ok(Ok(destination)) if destination.replaces_file() => {
                            self.replacing.set(Some(destination));
                            self.busy.set(false);
                        }
                        Ok(Ok(destination)) => self.publish(context, id, destination).await,
                        Ok(Err(error)) => self.export_failed(error),
                        Err(error) => self.export_failed(error.to_string()),
                    }
                }
            }
        });
    }

    fn replace(self) {
        if self.locked() {
            return;
        }
        let Some((context, Request::Export { id, .. })) = self
            .catalog
            .get_untracked()
            .zip(self.request.get_untracked())
        else {
            return;
        };
        if let Some(destination) = self.replacing.get_untracked() {
            self.replacing.set(None);
            self.busy.set(true);
            self.error.set(None);
            ui::spawn_for(self.owner, self.publish(context, id, destination));
        }
    }

    async fn publish(self, context: AppContext, id: String, destination: Arc<WorkspaceExport>) {
        let path = destination.destination().display().to_string();
        let result = blocking(move || {
            let payload =
                workspace_export_json(&context, &id).map_err(|error| error.to_string())?;
            destination
                .publish(&payload)
                .map_err(|error| error.to_string())
        })
        .await;
        match result {
            Ok(Ok(())) => {
                self.busy.set(false);
                self.notice
                    .set(format!("Exported workspace to {path}").into());
                self.close();
            }
            Ok(Err(error)) => self.export_failed(error),
            Err(error) => self.export_failed(error.to_string()),
        }
    }

    fn export_failed(self, error: String) {
        self.busy.set(false);
        self.error.set(Some(error.into()));
    }
}

fn prepare_export(path: &str) -> Result<WorkspaceExport, String> {
    let protected = catalog::workspace_export_files();
    WorkspaceExport::prepare(Path::new(path), &protected).map_err(|error| error.to_string())
}
