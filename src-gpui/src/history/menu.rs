//! History row and commit header actions.

use super::{History, commit_rewrite_dialog::Operation, ref_delete};
use crate::{branch_metadata, branch_panel::DialogSource, context_menu, history::icon, locale};
use gitwave_core::domain::{
    branch::BranchKind,
    history::{CommitRef, CommitRefKind, CommitSummary},
};
use gpui_kit::{
    base::{Button, ElementExt},
    component::WindowExt,
    prelude::*,
    *,
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy)]
enum Action {
    NewBranch,
    Tag,
    Checkout,
    Reset,
    Rewrite(Operation),
    CopySha,
    CopyInfo,
    RefCheckout,
    RefMerge,
    RefCopyName,
    RefDeleteTag,
    RefDeleteLocalBranch,
    RefDeleteRemoteBranch,
}

enum RefPopup {
    Local(context_menu::Menu<4>),
    Remote(context_menu::Menu<3>),
    Tag(context_menu::Menu<2>),
}

enum Popup {
    History {
        menu: Box<context_menu::Menu<8>>,
        copy_info: String,
        branch: Option<String>,
    },
    More(context_menu::Menu<3>),
    Reference {
        reference: CommitRef,
        menu: RefPopup,
    },
}

pub(super) struct CommitMenu {
    sha: String,
    subject: String,
    source: FocusHandle,
    popup: Popup,
}

fn commit_info_text(commit: &CommitSummary) -> String {
    let date = crate::history_time::absolute_timestamp(commit.time)
        // WebKit separates the English day period with ASCII space.
        .map(|text| {
            text.replace("\u{202f}AM", " AM")
                .replace("\u{202f}PM", " PM")
        })
        .unwrap_or_else(|| "(unknown date)".to_owned());
    format!(
        "{}\nAuthor: {}\nDate: {date}\n\n{}",
        commit.sha, commit.author, commit.message_summary
    )
}

impl History {
    pub(super) fn ref_context(
        &self,
        sha: String,
        source: FocusHandle,
        cx: &Context<Self>,
    ) -> crate::refs::OnContextMenu {
        let owner = cx.entity().downgrade();
        Rc::new(move |reference, origin, window, cx| {
            _ = owner.update(cx, |history, cx| {
                history.open_ref_menu(sha.clone(), reference, source.clone(), origin, window, cx);
            });
        })
    }

    fn menu_available(&self, window: &mut Window, cx: &mut App) -> bool {
        !window.has_active_dialog(cx)
            && self
                .owner
                .upgrade()
                .is_some_and(|owner| owner.read(cx).shows_history())
    }

    pub(super) fn open_ref_menu(
        &mut self,
        sha: String,
        reference: CommitRef,
        source: FocusHandle,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.menu_available(window, cx)
            || !self.commits.iter().any(|commit| {
                commit.sha == sha
                    && commit
                        .refs
                        .iter()
                        .any(|item| item.name == reference.name && item.kind == reference.kind)
            })
        {
            return;
        }
        self.select(sha.clone(), cx);
        let menu = match reference.kind {
            CommitRefKind::LocalBranch => {
                RefPopup::Local(context_menu::Menu::open(origin, window, cx))
            }
            CommitRefKind::RemoteBranch => {
                RefPopup::Remote(context_menu::Menu::open(origin, window, cx))
            }
            CommitRefKind::Tag => RefPopup::Tag(context_menu::Menu::open(origin, window, cx)),
        };
        self.show_menu(
            CommitMenu {
                sha,
                subject: String::new(),
                source,
                popup: Popup::Reference { reference, menu },
            },
            window,
            cx,
        );
    }

    pub(super) fn open_row_menu(
        &mut self,
        sha: String,
        source: FocusHandle,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.menu_available(window, cx) {
            return;
        }
        let Some(commit) = self.commits.iter().find(|commit| commit.sha == sha) else {
            return;
        };
        let copy_info = commit_info_text(commit);
        let subject = commit.message_summary.clone();
        self.select(sha.clone(), cx);
        let popup = Popup::History {
            menu: Box::new(context_menu::Menu::with_layout(
                origin,
                context_menu::MenuLayout::History,
                window,
                cx,
            )),
            copy_info,
            branch: self.branch.clone(),
        };
        self.show_menu(
            CommitMenu {
                sha,
                subject,
                source,
                popup,
            },
            window,
            cx,
        );
    }

    fn open_more_menu(
        &mut self,
        sha: String,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected.as_deref() != Some(sha.as_str()) || !self.menu_available(window, cx) {
            return;
        }
        let Some(details) = self.details.as_ref().filter(|details| details.sha == sha) else {
            return;
        };
        let subject = details
            .message_full
            .split('\n')
            .next()
            .unwrap_or_default()
            .to_owned();
        let popup = Popup::More(context_menu::Menu::with_layout(
            anchor,
            context_menu::MenuLayout::Dropdown,
            window,
            cx,
        ));
        self.show_menu(
            CommitMenu {
                sha,
                subject,
                source: self.more_focus.clone(),
                popup,
            },
            window,
            cx,
        );
    }

    fn show_menu(&mut self, menu: CommitMenu, window: &mut Window, cx: &mut Context<Self>) {
        _ = self
            .owner
            .update(cx, |owner, cx| owner.clear_sidebar_menus(cx));
        self.commit_menu = Some(menu);
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    pub(crate) fn clear_commit_menu(&mut self, cx: &mut Context<Self>) {
        if self.commit_menu.take().is_some() {
            cx.notify();
        }
    }

    fn dismiss_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<CommitMenu> {
        let menu = self.commit_menu.take()?;
        let source = if menu.source.is_rendered(window) {
            &menu.source
        } else {
            &self.list_focus
        };
        source.focus(window, cx);
        cx.notify();
        Some(menu)
    }

    fn apply(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(CommitMenu {
            sha,
            subject,
            popup,
            ..
        }) = self.dismiss_menu(window, cx)
        else {
            return;
        };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        if window.has_active_dialog(cx) || !owner.read(cx).shows_history() {
            return;
        }
        match action {
            Action::CopySha => crate::ui::copy_and_report(sha, cx),
            Action::CopyInfo => {
                if let Popup::History { copy_info, .. } = popup {
                    crate::ui::copy_and_report(copy_info, cx);
                }
            }
            Action::RefCheckout
            | Action::RefMerge
            | Action::RefCopyName
            | Action::RefDeleteTag
            | Action::RefDeleteLocalBranch
            | Action::RefDeleteRemoteBranch => {
                if let Popup::Reference { reference, .. } = popup {
                    self.apply_ref_action(action, reference, sha, window, cx);
                }
            }
            Action::Tag => {
                let branches = owner.read(cx).branch_panel();
                branches.update(cx, |panel, cx| {
                    panel.open_tags(sha, DialogSource::History, window, cx);
                });
            }
            Action::Checkout => {
                if self.head.as_ref() != Some(&sha) {
                    let branches = owner.read(cx).branch_panel();
                    branches.update(cx, |panel, cx| panel.checkout_commit(sha, window, cx));
                }
            }
            Action::Reset => {
                if let Popup::History {
                    branch: Some(branch),
                    ..
                } = popup
                    && self.branch.as_ref() == Some(&branch)
                {
                    let branches = owner.read(cx).branch_panel();
                    branches.update(cx, |panel, cx| panel.open_reset(branch, sha, window, cx));
                }
            }
            Action::Rewrite(operation) => {
                let close_on_error = matches!(popup, Popup::More(_));
                owner.read(cx).branch_panel().update(cx, |panel, cx| {
                    panel.open_rewrite(operation, sha, subject, close_on_error, window, cx)
                });
            }
            Action::NewBranch => {
                let branches = owner.read(cx).branch_panel();
                branches.update(cx, |panel, cx| {
                    let short = sha.chars().take(7).collect();
                    panel.open_metadata(
                        branch_metadata::Kind::Create { tip: sha },
                        short,
                        DialogSource::History,
                        window,
                        cx,
                    );
                });
            }
        }
    }

    fn apply_ref_action(
        &mut self,
        action: Action,
        reference: CommitRef,
        sha: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(action, Action::RefCopyName) {
            return crate::ui::copy_and_report(reference.name, cx);
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let name = reference.name;
        if reference.kind == CommitRefKind::LocalBranch
            && self.branch.as_deref() == Some(name.as_str())
        {
            return;
        }
        let panel = owner.read(cx).branch_panel();
        match (action, reference.kind) {
            (Action::RefDeleteTag, CommitRefKind::Tag) => {
                panel.update(cx, |panel, cx| {
                    panel.open_ref_delete(ref_delete::Kind::Tag, name, sha, window, cx)
                });
            }
            (Action::RefDeleteLocalBranch, CommitRefKind::LocalBranch) => {
                panel.update(cx, |panel, cx| {
                    panel.open_ref_delete(ref_delete::Kind::LocalBranch, name, sha, window, cx)
                });
            }
            (Action::RefDeleteRemoteBranch, CommitRefKind::RemoteBranch) => {
                panel.update(cx, |panel, cx| {
                    panel.open_ref_delete(ref_delete::Kind::RemoteBranch, name, sha, window, cx)
                });
            }
            (Action::RefMerge, CommitRefKind::LocalBranch) if self.branch.is_some() => {
                panel.update(cx, |panel, cx| panel.open_merge(name, sha, window, cx));
            }
            (Action::RefCheckout, CommitRefKind::LocalBranch | CommitRefKind::RemoteBranch) => {
                let kind = if reference.kind == CommitRefKind::LocalBranch {
                    BranchKind::Local
                } else {
                    BranchKind::Remote
                };
                panel.update(cx, |panel, cx| {
                    panel.checkout(kind, name, DialogSource::History, Some(sha), window, cx);
                });
            }
            _ => {}
        }
    }

    pub(crate) fn render_commit_menu(
        &self,
        owner: WeakEntity<Self>,
        can_write: bool,
        rebase_paused: bool,
    ) -> Option<AnyElement> {
        let menu = self.commit_menu.as_ref()?;
        let close_owner = owner.clone();
        let close = move |window: &mut Window, cx: &mut App| {
            _ = close_owner.update(cx, |history, cx| history.dismiss_menu(window, cx));
        };
        let apply = move |action, window: &mut Window, cx: &mut App| {
            _ = owner.update(cx, |history, cx| history.apply(action, window, cx));
        };
        let current = self.head.as_ref() == Some(&menu.sha);
        let item = |action, section, key, icon| context_menu::Item {
            action,
            label: locale::commit_message(section, key).into(),
            icon,
            enabled: match action {
                Action::CopySha | Action::CopyInfo => true,
                Action::Checkout => can_write && !current,
                _ => can_write,
            },
            dangerous: false,
            disabled_hint: (current && matches!(action, Action::Checkout))
                .then(|| locale::commit_message("menu", "checkoutIsHead")),
            separator_before: matches!(
                action,
                Action::Checkout | Action::Rewrite(Operation::CherryPick) | Action::CopySha
            ),
        };
        Some(match &menu.popup {
            Popup::Reference { reference, menu } => {
                let current = reference.kind == CommitRefKind::LocalBranch
                    && self.branch.as_deref() == Some(reference.name.as_str());
                let item = |action, key, icon, enabled, disabled_hint| context_menu::Item {
                    action,
                    label: locale::branches(key).into(),
                    icon,
                    enabled,
                    dangerous: false,
                    disabled_hint,
                    separator_before: false,
                };
                let checkout = item(
                    Action::RefCheckout,
                    "menu.checkout",
                    "git-branch",
                    can_write && !current,
                    current.then(|| locale::branches("row.current")),
                );
                let copy = item(
                    Action::RefCopyName,
                    if reference.kind == CommitRefKind::Tag {
                        "menu.copyTagName"
                    } else {
                        "menu.copyName"
                    },
                    "copy",
                    true,
                    None,
                );
                let label = reference.name.clone().into();
                match menu {
                    RefPopup::Local(popup) => popup.render(
                        "history-local-ref-menu",
                        label,
                        [
                            checkout,
                            item(
                                Action::RefMerge,
                                "menu.mergeIntoCurrent",
                                "git-merge",
                                can_write && !rebase_paused && !current && self.branch.is_some(),
                                (current || self.branch.is_none())
                                    .then(|| locale::branches("guard.current")),
                            ),
                            context_menu::Item {
                                dangerous: true,
                                ..item(
                                    Action::RefDeleteLocalBranch,
                                    "delete",
                                    "trash",
                                    can_write && !current,
                                    current.then(|| locale::branches("guard.currentBranch")),
                                )
                            },
                            copy,
                        ],
                        close,
                        apply,
                    ),
                    RefPopup::Remote(popup) => popup.render(
                        "history-remote-ref-menu",
                        label,
                        [
                            checkout,
                            context_menu::Item {
                                dangerous: true,
                                ..item(
                                    Action::RefDeleteRemoteBranch,
                                    "deleteRemote.menuItem",
                                    "trash",
                                    can_write,
                                    None,
                                )
                            },
                            copy,
                        ],
                        close,
                        apply,
                    ),
                    RefPopup::Tag(popup) => popup.render(
                        "history-tag-ref-menu",
                        label,
                        [
                            context_menu::Item {
                                action: Action::RefDeleteTag,
                                label: locale::tag_message("menu", "delete").into(),
                                icon: "trash",
                                enabled: can_write,
                                dangerous: true,
                                disabled_hint: None,
                                separator_before: false,
                            },
                            copy,
                        ],
                        close,
                        apply,
                    ),
                }
            }
            Popup::History {
                menu: popup,
                branch,
                ..
            } => popup.render(
                "history-commit-menu",
                menu.sha.clone().into(),
                [
                    item(Action::NewBranch, "menu", "newBranch", "git-branch"),
                    item(Action::Tag, "menu", "newTag", "tag"),
                    item(
                        Action::Checkout,
                        "menu",
                        "checkoutCommit",
                        "corner-down-right",
                    ),
                    context_menu::Item {
                        label: locale::commit_message("menu", "resetToHere")
                            .replace("{{branch}}", branch.as_deref().unwrap_or("HEAD"))
                            .into(),
                        enabled: can_write && branch.is_some() && self.branch == *branch,
                        disabled_hint: self
                            .branch
                            .is_none()
                            .then(|| locale::commit_message("menu", "resetDetached")),
                        ..item(Action::Reset, "menu", "resetToHere", "rotate-ccw")
                    },
                    item(
                        Action::Rewrite(Operation::CherryPick),
                        "menu",
                        "cherryPick",
                        "cherry",
                    ),
                    item(
                        Action::Rewrite(Operation::Revert),
                        "menu",
                        "revert",
                        "undo-2",
                    ),
                    item(Action::CopySha, "menu", "copySha", "copy"),
                    item(Action::CopyInfo, "menu", "copyInfo", "file-text"),
                ],
                close,
                apply,
            ),
            Popup::More(popup) => popup.render(
                "commit-more-menu",
                locale::commit_message("header", "moreActions").into(),
                [
                    item(Action::Tag, "header", "tag", "tag"),
                    context_menu::Item {
                        separator_before: false,
                        ..item(
                            Action::Rewrite(Operation::CherryPick),
                            "action",
                            "cherryPick",
                            "cherry",
                        )
                    },
                    item(
                        Action::Rewrite(Operation::Revert),
                        "action",
                        "revert",
                        "undo-2",
                    ),
                ],
                close,
                apply,
            ),
        })
    }

    pub(super) fn more_actions(&self, sha: &str, cx: &Context<Self>) -> impl IntoElement + use<> {
        let label = locale::commit_message("header", "moreActions");
        let origin = Rc::new(Cell::new(Point::default()));
        let click_origin = origin.clone();
        let sha = sha.to_owned();
        div()
            .id("commit-more-trigger")
            .flex_none()
            .on_prepaint(move |bounds, _, _| origin.set(bounds.bottom_right()))
            .child(
                Button::new("commit-more-actions")
                    .track_focus(&self.more_focus)
                    .accessibility_label(label)
                    .aria_expanded(
                        self.commit_menu
                            .as_ref()
                            .is_some_and(|menu| matches!(menu.popup, Popup::More(_))),
                    )
                    .h(px(28.))
                    .px(px(8.))
                    .gap_2()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .hover(|button| button.bg(rgb(crate::palette::secondary())))
                    .focus_visible(|button| {
                        button
                            .border_1()
                            .border_color(rgb(crate::palette::accent()))
                    })
                    .child(label)
                    .child(icon("chevron-down", 12.))
                    .on_click(cx.listener(move |history, _, window, cx| {
                        history.open_more_menu(sha.clone(), click_origin.get(), window, cx);
                    })),
            )
    }
}
