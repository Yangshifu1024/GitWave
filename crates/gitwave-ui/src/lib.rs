mod about;
mod ai_preview;
mod ai_settings;
mod auto_refresh;
mod blame;
mod branches;
mod catalog;
mod changes;
mod commit_actions;
mod compare;
mod external_tools;
mod health;
mod history_search;
mod history_view;
mod hooks;
mod ignore_rules;
mod image_diff;
mod interactive_rebase;
mod layout;
mod legacy_preferences;
mod lfs;
mod locale;
mod operation_log;
mod palette_actions;
mod path_history;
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
mod workbench;
mod workspace_transfer;
mod worktrees;

use nsh_core::prelude::*;
use nsh_core::{desktop::WindowAttributes, element::desktop::window};

#[native_module("gitwave/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    locale::install();
    let close_request = signal(0_u64);
    let mut attributes = WindowAttributes::default();
    attributes.close_on_press = Some(false);
    window()
        .id("main")
        .attributes(attributes)
        .on_close_press(move |_| close_request.update(|request| *request = request.wrapping_add(1)))
        .content(move || workbench::workbench(close_request))
}
