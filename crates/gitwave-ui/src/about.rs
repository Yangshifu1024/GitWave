use std::path::PathBuf;

use gitwave_core::application::desktop_services::{open_in_browser, open_in_file_manager};
use nsh_core::{
    element::{app_info, asset},
    prelude::*,
    t,
};

use crate::{chrome, ui};

pub(crate) fn dialog_content(
    open: Signal<bool>,
    notice: Signal<SharedString>,
    data_directory: Option<PathBuf>,
) -> impl IntoElement {
    dynamic(move || {
        open.get().then(|| {
            let data_directory = data_directory.clone();
            let version = app_info()
                .and_then(|app| app.version)
                .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
            let close = move || open.set(false);
            let title = || t!("about.title");
            let opening = signal(false);
            let error = signal(None);
            ui::dialog()
                .label(title)
                .on_cancel(close)
                .child(ui::dialog_body_with_backdrop(
                    view()
                        .p_4()
                        .gap_3()
                        .child(ui::dialog_heading(title, close))
                        .child(
                            view()
                                .items_center()
                                .gap_3()
                                .py_4()
                                .text_center()
                                .child(
                                    view()
                                        .role(AccessibilityRole::Image)
                                        .label(|| t!("about.appIconAlt"))
                                        .child(image(asset!("about-icon.png")).size(px(80.0)).rounded(px(12.0))),
                                )
                                .child(
                                    view()
                                        .items_center()
                                        .child(text("GitWave").app_class("text-lg font-semibold"))
                                        .child(text(format!("v{version}")).select_text().app_class("text-sm text-muted-foreground")),
                                )
                                .child(
                                    text(|| t!("about.slogan"))
                                        .max_w(px(320.0))
                                        .app_class("text-sm text-muted-foreground"),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_center()
                                        .mt_2()
                                        .gap_2()
                                        .child(
                                            ui::dialog_secondary()
                                                .gap_1()
                                                .child(chrome::icon(chrome::glyph::OPEN_FOLDER, 14.0))
                                                .child(text(|| t!("about.appData")))
                                                .disabled(opening)
                                                .on_press(move || {
                                                    let directory = data_directory.clone();
                                                    open_link(opening, error, notice, move || {
                                                        let directory = directory.ok_or_else(|| {
                                                            "Could not locate GitWave application data".to_owned()
                                                        })?;
                                                        open_in_file_manager(&directory)
                                                    });
                                                }),
                                        )
                                        .child(
                                            ui::dialog_secondary()
                                                .child(text(|| t!("about.github")))
                                                .disabled(opening)
                                                .on_press(move || {
                                                    open_link(opening, error, notice, || {
                                                        open_in_browser(
                                                            "https://github.com/Yangshifu1024/GitWave",
                                                        )
                                                    });
                                                }),
                                        ),
                                )
                                .child(dynamic(move || error.get().map(ui::dialog_error))),
                        ),
                    480.0,
                    true,
                    close,
                ))
        })
    })
}

fn open_link(
    opening: Signal<bool>,
    error: Signal<Option<SharedString>>,
    notice: Signal<SharedString>,
    launch: impl FnOnce() -> Result<(), String> + Send + 'static,
) {
    if opening.get_untracked() {
        return;
    }
    opening.set(true);
    error.set(None);
    spawn(async move {
        let result = blocking(launch)
            .await
            .map_err(|error| error.to_string())
            .and_then(|result| result);
        opening.set(false);
        if let Err(message) = result {
            let message = SharedString::from(message);
            error.set(Some(message.clone()));
            notice.set(message);
        }
    });
}
