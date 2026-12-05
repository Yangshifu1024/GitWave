mod about;
mod ai_preview;
mod ai_settings;
mod appearance;
mod auto_refresh;
mod blame;
mod branches;
mod catalog;
mod changes;
mod chrome;
mod commit_actions;
mod confirmation;
mod external_tools;
mod health;
mod history_search;
mod history_view;
mod hooks;
mod ignore_rules;
mod image_diff;
mod interactive_rebase;
mod layout;
mod lfs;
mod locale;
mod palette_actions;
mod pr_description;
mod quit_guard;
mod reflog;
mod remotes;
mod repository_add;
mod repository_setup;
mod settings;
mod ssh_settings;
mod stashes;
mod submodules;
mod sync;
mod tags;
mod ui;
mod updater_feedback;
mod workbench;
mod workspace_transfer;
mod worktrees;

use std::path::PathBuf;

use gitwave_core::{
    application::AppContext,
    domain::{error::Result, workspace::Workspace},
};
use nsh_core::prelude::*;
use nsh_core::{
    desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes},
    element::{AssetFile, desktop},
};

pub type Catalog = (AppContext, Vec<Workspace>, Option<String>);

pub fn bundled_assets() -> &'static [AssetFile] {
    nsh_core::element::assets!()
}

fn window_attributes(transparent: bool) -> WindowAttributes {
    let mut attributes = WindowAttributes::default();
    attributes.close_on_press = Some(false);
    attributes.min_size = Some(Some(size(px(1024.0), px(768.0))));
    attributes.transparent = Some(transparent);
    let mut title_bar = TitleBarOptions::default();
    title_bar.style = TitleBarStyle::Hidden;
    title_bar.height = Some(px(layout::TITLE_BAR_HEIGHT));
    if cfg!(target_os = "macos") {
        title_bar.controls_offset = Some(point(px(14.0), px(10.0)));
    }
    attributes.title_bar = Some(title_bar);
    attributes
}

pub fn window(
    open_catalog: impl Fn() -> Result<Catalog> + Copy + Send + 'static,
    data_directory: Option<PathBuf>,
    protected_export_paths: fn() -> Vec<PathBuf>,
) -> impl IntoElement {
    locale::install();
    appearance::Preferences::new();
    let close_request = signal(0_u64);
    // Enable window transparency at creation on macOS/Windows so saved glass
    // themes that load asynchronously never composite translucent surfaces over
    // an opaque-black backing; plain themes paint an opaque root background.
    let attributes = window_attributes(cfg!(any(target_os = "macos", target_os = "windows")));
    desktop::window()
        .id("main")
        .attributes(attributes)
        .on_close_press(move |_| close_request.update(|request| *request = request.wrapping_add(1)))
        .content(move || {
            workbench::workbench(
                close_request,
                open_catalog,
                data_directory.clone(),
                protected_export_paths,
            )
        })
}

#[cfg(test)]
mod tests {
    use super::window_attributes;
    use nsh_core::desktop::TitleBarStyle;
    use nsh_core::prelude::*;

    #[test]
    fn window_attributes_preserves_chrome_and_guard_for_both_modes() {
        for transparent in [false, true] {
            let attrs = window_attributes(transparent);
            assert_eq!(attrs.transparent, Some(transparent));
            assert_eq!(attrs.close_on_press, Some(false));
            assert_eq!(attrs.min_size, Some(Some(size(px(1024.0), px(768.0)))));
            let title_bar = attrs.title_bar.expect("custom title bar configured");
            assert_eq!(title_bar.style, TitleBarStyle::Hidden);
            assert_eq!(title_bar.height, Some(px(crate::layout::TITLE_BAR_HEIGHT)));
        }
    }
}
