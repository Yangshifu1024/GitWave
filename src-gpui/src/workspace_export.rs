//! Export a selected workspace through the existing transfer file protocol.
use crate::{Workbench, data, history::icon, locale, status, ui};
use anyhow::{Context as _, ensure};
use gitwave_core::{
    application::{AppContext, use_cases::workspace_export_json},
    domain::{error::AppError, error_codes::usecases::TRANSFER_WRITE_FAILED},
};
use gpui_kit::{
    component::{
        WindowExt,
        input::{Input, InputEvent, InputState},
    },
    prelude::*,
    *,
};
use std::{
    cell::Cell,
    io::Write,
    path::{Path, PathBuf},
};

fn text(key: &str) -> &'static str {
    locale::commit_message("workspace", key)
}

pub(crate) fn open(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let view = owner.read(cx);
    let Some(index) = view.workspace.filter(|_| view.catalog.editable) else {
        return;
    };
    let workspace = &view.catalog.workspaces[index];
    let filename = default_filename(&workspace.name);
    let id = workspace.id.clone();
    let core = view.catalog.context.clone();
    let database = view.catalog.database.clone();
    owner.update(cx, |owner, cx| owner.close_workspace_menu(window, cx));
    let export = cx.new(|cx| Export::new(core, id, database, filename, window, cx));
    let focus = export.read(cx).input.read(cx).focus_handle(cx);
    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            focus.focus(window, cx);
        }
        let busy = export.read(cx).busy;
        let cancel = export.clone();
        let dismissed = export.clone();
        let close = export.clone();
        ui::dialog_surface(
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| !cancel.read(cx).busy)
                .on_close(move |_, _, cx| dismissed.update(cx, |export, _| export.closed = true)),
            window,
            text("exportTitle"),
            0.9,
            480.,
            export.clone(),
        )
        .title(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .id("export-workspace-heading")
                        .role(Role::Heading)
                        .child(text("exportTitle")),
                )
                .child(
                    gpui_kit::base::Button::new("close-export-workspace")
                        .disabled(busy)
                        .accessibility_label(locale::commit_message("action", "close"))
                        .size(px(24.))
                        .rounded_full()
                        .bg(rgb(0xdfdfdf))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("x", 14.))
                        .on_click(move |_, window, cx| {
                            close.update(cx, |export, cx| export.cancel(window, cx))
                        }),
                ),
        )
    });
}

fn default_filename(name: &str) -> String {
    let safe = name.replace(
        |ch: char| ch.is_control() || r#"<>:"/\|?*"#.contains(ch),
        "_",
    );
    let safe = safe.trim_matches(|ch: char| ch == '.' || ch.is_whitespace());
    let base = if safe.is_empty() { "workspace" } else { safe };
    let prefix = if reserved_windows_name(base) { "_" } else { "" };
    format!("{prefix}{base}.gitwave-workspace.json")
}

fn reserved_windows_name(name: &str) -> bool {
    let token = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        token.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    token
        .strip_prefix("COM")
        .or_else(|| token.strip_prefix("LPT"))
        .is_some_and(|number| {
            matches!(
                number,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn publish(path: &Path, catalog: &Path, payload: &str) -> anyhow::Result<()> {
    if cfg!(windows) {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .context("Choose a file path")?;
        ensure!(
            !name.contains(':') && !reserved_windows_name(name),
            "Choose an ordinary file name"
        );
    }
    let destination = data::workspace_export_destination(path, catalog)?;
    let parent = destination
        .parent()
        .context("Choose a destination directory")?;
    let mut export = tempfile::NamedTempFile::new_in(parent)?;
    export.write_all(payload.as_bytes())?;
    export.as_file().sync_all()?;
    ensure!(
        data::workspace_export_destination(path, catalog)? == destination,
        "The export directory changed while preparing the transfer"
    );
    export.persist(destination)?;
    Ok(())
}

struct Export {
    core: AppContext,
    id: String,
    database: PathBuf,
    input: Entity<InputState>,
    busy: bool,
    closed: bool,
    error: Option<String>,
}

impl Export {
    fn new(
        core: AppContext,
        id: String,
        database: PathBuf,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(initial)
                .placeholder(text("exportPathPlaceholder"))
        });
        cx.subscribe_in(
            &input,
            window,
            |export, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => export.submit(window, cx),
                InputEvent::Change => {
                    export.error = None;
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        Self {
            core,
            id,
            database,
            input,
            busy: false,
            closed: false,
            error: None,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self
            .input
            .read(cx)
            .value()
            .trim_matches(locale::web_whitespace)
            .to_owned();
        if self.closed || self.busy || path.is_empty() {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let core = self.core.clone();
        let id = self.id.clone();
        let database = self.database.clone();
        let operation = cx.background_executor().spawn(async move {
            let exported = workspace_export_json(&core, &id)?;
            publish(Path::new(&path), &database, &exported).map_err(|error| {
                AppError::unknown_with(
                    TRANSFER_WRITE_FAILED,
                    format!("write transfer file: {error}"),
                    &[("error", error.to_string())],
                )
            })?;
            Ok::<_, AppError>(path)
        });
        cx.spawn_in(window, async move |export, cx| {
            let result = operation.await;
            _ = cx.update(|window, cx| match result {
                Ok(path) => {
                    status::notice(text("exported").replace("{{path}}", &path), true, cx);
                    _ = export.update(cx, |export, cx| export.close(window, cx));
                }
                Err(error) => {
                    _ = export.update(cx, |export, cx| {
                        export.busy = false;
                        export.error = Some(locale::app_error(&error));
                        export.input.read(cx).focus_handle(cx).focus(window, cx);
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.busy {
            self.close(window, cx);
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.closed {
            self.closed = true;
            window.close_dialog(cx);
        }
    }
}

impl Render for Export {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let enabled = !self.busy
            && !self
                .input
                .read(cx)
                .value()
                .trim_matches(locale::web_whitespace)
                .is_empty();
        div()
            .id("export-workspace")
            .flex()
            .flex_col()
            .gap_3()
            .child(text("exportDescription"))
            .child(
                Input::new(&self.input)
                    .disabled(self.busy)
                    .aria_label(text("exportPathPlaceholder")),
            )
            .when_some(self.error.as_ref(), |body, error| {
                body.child(
                    div()
                        .id("export-workspace-error")
                        .role(Role::Alert)
                        .text_color(rgb(0xc23d43))
                        .child(error.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        ui::button(
                            locale::commit_message("action", "cancel"),
                            !self.busy,
                            cx.listener(|export, _, window, cx| export.cancel(window, cx)),
                        )
                        .w(px(110.)),
                    )
                    .child(
                        ui::primary(ui::button(
                            locale::commit_message("action", "export"),
                            enabled,
                            cx.listener(|export, _, window, cx| export.submit(window, cx)),
                        ))
                        .flex_1(),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::default_filename;

    #[test]
    fn default_export_filename_is_one_portable_component() {
        assert_eq!(
            default_filename("GPUI Replay"),
            "GPUI Replay.gitwave-workspace.json"
        );
        assert_eq!(
            default_filename("../example"),
            "_example.gitwave-workspace.json"
        );
        assert_eq!(default_filename("NUL"), "_NUL.gitwave-workspace.json");
        assert_eq!(default_filename("..."), "workspace.gitwave-workspace.json");
    }
}
