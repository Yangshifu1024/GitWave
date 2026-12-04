use gitwave_core::infrastructure::external_tools;
use nsh_core::{element::app_info, prelude::*, t};

pub(crate) fn dialog_content(open: Signal<bool>, notice: Signal<SharedString>) -> impl IntoElement {
    dynamic(move || {
        open.get().then(|| {
            let version = app_info()
                .and_then(|app| app.version)
                .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
            crate::ui::dialog()
                .label(|| t!("about.title"))
                .on_cancel(move || open.set(false))
                .child(crate::ui::dialog_body(
                    view()
                        .p_4()
                        .gap_3()
                        .child(crate::ui::dialog_heading(
                            || t!("about.title"),
                            move || open.set(false),
                        ))
                        .child(text(format!("v{version}")).select_text())
                        .child(text(|| t!("about.slogan")))
                        .child(
                            crate::ui::dialog_actions()
                                .child(
                                    crate::ui::dialog_secondary()
                                        .child(text(|| t!("about.appData")))
                                        .on_press(move || {
                                            let directory =
                                                crate::catalog::Profile::current().directory();
                                            open_link(notice, move || {
                                                let directory = directory.ok_or_else(|| {
                                                    "Could not locate GitWave application data"
                                                        .to_owned()
                                                })?;
                                                external_tools::open_in_file_manager(&directory)
                                            });
                                        }),
                                )
                                .child(
                                    crate::ui::dialog_secondary()
                                        .child(text(|| t!("about.github")))
                                        .on_press(move || {
                                            open_link(notice, || {
                                                external_tools::open_in_browser(
                                                    "https://github.com/Yangshifu1024/GitWave",
                                                )
                                            });
                                        }),
                                )
                                .child(
                                    crate::ui::dialog_secondary()
                                        .child(text(|| t!("common.close")))
                                        .on_press(move || open.set(false)),
                                ),
                        ),
                    440.0,
                ))
        })
    })
}

fn open_link(
    notice: Signal<SharedString>,
    launch: impl FnOnce() -> Result<(), String> + Send + 'static,
) {
    spawn(async move {
        match blocking(launch).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => notice.set(error.into()),
            Err(error) => notice.set(error.to_string().into()),
        }
    });
}
