//! Context actions for one unstaged file.
use crate::{context_menu, locale};
use gitwave_core::domain::working_copy::{FileChange, FileStatusKind};
use gpui_kit::*;

#[derive(Clone, Copy)]
pub enum Action {
    Discard,
    Ignore,
}

pub struct Menu {
    pub file: FileChange,
    pub source: FocusHandle,
    popup: context_menu::Menu<2>,
}

impl Menu {
    pub fn open(
        file: FileChange,
        source: FocusHandle,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        Self {
            file,
            source,
            popup: context_menu::Menu::open(origin, window, cx),
        }
    }

    pub fn render(
        &self,
        close: impl Fn(&mut Window, &mut App) + Clone + 'static,
        apply: impl Fn(Action, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        self.popup.render(
            "file-context-menu",
            self.file.path.clone().into(),
            [
                context_menu::Item {
                    action: Action::Discard,
                    label: locale::changes("discard", "menu").into(),
                    icon: "trash",
                    enabled: self.file.kind != FileStatusKind::Renamed,
                    dangerous: true,
                    disabled_hint: Some(locale::changes("discard", "renamedDisabled")),
                    separator_before: false,
                },
                context_menu::Item {
                    action: Action::Ignore,
                    label: locale::changes("ignore", "menu").into(),
                    icon: "eye-off",
                    enabled: self.file.kind == FileStatusKind::Untracked
                        && self.file.path != ".gitignore",
                    dangerous: false,
                    separator_before: false,
                    disabled_hint: Some(locale::changes(
                        "ignore",
                        if self.file.path == ".gitignore" {
                            "ignoreGitignoreDisabled"
                        } else {
                            "onlyUntrackedDisabled"
                        },
                    )),
                },
            ],
            close,
            apply,
        )
    }
}
