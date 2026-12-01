//! Application identity and links for the desktop preview.
use crate::{history::icon, locale, ui};
use gitwave_core::infrastructure::external_tools;
use gpui_kit::{component::WindowExt, prelude::*, *};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

const GITHUB: &str = "https://github.com/Yangshifu1024/GitWave";

actions!(about, [Open]);

pub(crate) fn version_label() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        format!(
            "v{}",
            release_config()["version"]
                .as_str()
                .expect("application version")
        )
    })
}

pub(crate) fn release_config() -> &'static serde_json::Value {
    static CONFIG: OnceLock<serde_json::Value> = OnceLock::new();
    CONFIG.get_or_init(|| {
        serde_json::from_str(include_str!("../../src-tauri/tauri.conf.json"))
            .expect("bundled Tauri config")
    })
}

pub(crate) fn open(database: &Path, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let directory = database
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let about = cx.new(|_| About {
        directory,
        error: None,
        opening: false,
    });
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        ui::dialog_surface(
            cx,
            dialog.on_ok(|_, _, _| false).overlay_closable(true),
            window,
            locale::about("title"),
            0.9,
            480.,
            about.clone(),
        )
    });
}

struct About {
    directory: PathBuf,
    error: Option<String>,
    opening: bool,
}

#[derive(Clone, Copy)]
enum Link {
    AppData,
    GitHub,
}

impl About {
    fn open_link(&mut self, link: Link, cx: &mut Context<Self>) {
        if self.opening {
            return;
        }
        self.opening = true;
        self.error = None;
        cx.notify();
        let path = self.directory.clone();
        let task = cx.background_executor().spawn(async move {
            match link {
                Link::AppData => external_tools::open_in_file_manager(&path),
                Link::GitHub => external_tools::open_in_browser(GITHUB),
            }
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            _ = view.update(cx, |view, cx| {
                view.opening = false;
                view.error = result.err();
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for About {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        static ICON: OnceLock<Arc<Image>> = OnceLock::new();
        let artwork = ICON.get_or_init(|| {
            Arc::new(Image::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../public/app-icon.png").to_vec(),
            ))
        });
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .py_4()
            .text_center()
            .child(
                div()
                    .id("gitwave-app-icon")
                    .role(Role::Image)
                    .aria_label(locale::about("appIconAlt"))
                    .child(img(artwork.clone()).size(px(80.)).rounded(px(12.))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("GitWave"),
                    )
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(rgb(crate::palette::text_muted()))
                            .child(version_label()),
                    ),
            )
            .child(
                div()
                    .max_w(px(320.))
                    .text_size(px(14.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(locale::about("slogan")),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .mt_2()
                    .child(
                        ui::button(
                            cx,
                            locale::about("appData"),
                            !self.opening,
                            cx.listener(|view, _, _, cx| view.open_link(Link::AppData, cx)),
                        )
                        .flex_row_reverse()
                        .gap_1()
                        .child(icon("folder-open", 14.)),
                    )
                    .child(
                        ui::button(
                            cx,
                            locale::about("github"),
                            !self.opening,
                            cx.listener(|view, _, _, cx| view.open_link(Link::GitHub, cx)),
                        )
                        .flex_row_reverse()
                        .gap_1()
                        .child(icon("github", 14.)),
                    ),
            )
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    div()
                        .id("about-open-error")
                        .role(Role::Alert)
                        .text_color(rgb(0xc23d43))
                        .child(error.clone()),
                )
            })
    }
}
