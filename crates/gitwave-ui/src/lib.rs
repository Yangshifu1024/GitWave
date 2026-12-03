use nsh_base::{button, theme};
use nsh_core::element::desktop::window;
use nsh_core::file_dialog::OpenDialog;
use nsh_core::prelude::*;

#[native_module("gitwave/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    let message = signal(SharedString::from("No repository selected"));

    window().id("main").content(move || {
        view()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .bg(move || theme().background)
            .text_color(move || theme().foreground)
            .child(text(message))
            .child(
                button()
                    .child(text("Choose a repository folder"))
                    .on_press(move || {
                        spawn(async move {
                            match pick_paths(OpenDialog::folders()).await {
                                Ok(Some(paths)) => {
                                    if let Some(path) = paths.first() {
                                        message.set(path.display().to_string().into());
                                    }
                                }
                                Ok(None) => {}
                                Err(error) => message.set(error.to_string().into()),
                            }
                        });
                    }),
            )
    })
}
