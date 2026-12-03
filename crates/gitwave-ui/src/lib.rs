mod branches;
mod catalog;
mod changes;
mod history_view;
mod stashes;
mod sync;
mod workbench;

use nsh_core::element::desktop::window;
use nsh_core::prelude::*;

#[native_module("gitwave/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    window().id("main").content(workbench::workbench)
}
