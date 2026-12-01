//! Branch → PR. Drafts a description and reviews a GitHub target.
//! Creating the pull request waits for an explicit click.
use crate::{Workbench, locale, native_runtime, ui};
use gitwave_core::application::use_cases::{generate_pr_description, selected_repo_path};
use gitwave_core::infrastructure::github_pr::{self, Target};
use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::*,
    *,
};

actions!(
    pr_dialog,
    [NewBranch, PullBranch, PushBranch, OpenPr, OpenPrPreview]
);

fn text(key: &str) -> &'static str {
    locale::commit_message("pr", key)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct MenuAvailability {
    pub(crate) new_branch: bool,
    pub(crate) sync: bool,
    pub(crate) pr: bool,
}

impl MenuAvailability {
    pub(crate) fn for_repo(repo: Option<&crate::repository::RepoView>, sync_busy: bool) -> Self {
        let Some(repo) = repo else {
            return Self::default();
        };
        Self {
            new_branch: repo.can_create_branch(),
            sync: repo.can_sync_branch() && !sync_busy,
            pr: repo.can_describe_pr(),
        }
    }
}

pub(crate) fn native_menu(availability: MenuAvailability) -> Menu {
    Menu::new(locale::menu("menus.branch")).items([
        branch_item("branch.new.label", NewBranch, availability.new_branch),
        branch_item("branch.pull.label", PullBranch, availability.sync),
        branch_item("branch.push.label", PushBranch, availability.sync),
        preview_item(availability.pr),
        workspace_edit_item(availability.pr),
    ])
}

fn branch_item(key: &'static str, action: impl Action, enabled: bool) -> MenuItem {
    let label = locale::menu(key);
    if enabled {
        MenuItem::action(label, action)
    } else {
        MenuItem::action(label, crate::workspace_edit::UnavailableWorkspaceAction).disabled(true)
    }
}

fn preview_item(enabled: bool) -> MenuItem {
    let label = locale::ai_preview("pr");
    if enabled {
        MenuItem::action(label, OpenPrPreview)
    } else {
        MenuItem::action(label, crate::workspace_edit::UnavailableWorkspaceAction).disabled(true)
    }
}

fn workspace_edit_item(enabled: bool) -> MenuItem {
    crate::workspace_edit::selected_workspace_item("branch.pr.label", OpenPr, enabled)
}

pub(crate) fn menu(
    focus: &FocusHandle,
    availability: MenuAvailability,
) -> impl IntoElement + use<> {
    let focus = focus.clone();
    Button::new("branch-application-menu")
        .small()
        .ghost()
        .track_focus(&focus)
        .label(locale::menu("menus.branch"))
        .dropdown_menu(move |menu, _, _| {
            menu.action_context(focus.clone())
                .item(branch_popup(
                    locale::menu("branch.new.label"),
                    IconName::GitBranch,
                    NewBranch,
                    availability.new_branch,
                ))
                .item(branch_popup(
                    locale::menu("branch.pull.label"),
                    IconName::ArrowDown,
                    PullBranch,
                    availability.sync,
                ))
                .item(branch_popup(
                    locale::menu("branch.push.label"),
                    IconName::ArrowUp,
                    PushBranch,
                    availability.sync,
                ))
                .item(branch_popup(
                    locale::ai_preview("pr"),
                    IconName::GitPullRequest,
                    OpenPrPreview,
                    availability.pr,
                ))
                .item(branch_popup(
                    locale::menu("branch.pr.label"),
                    IconName::GitPullRequest,
                    OpenPr,
                    availability.pr,
                ))
        })
}

fn branch_popup(
    label: &'static str,
    icon: IconName,
    action: impl Action,
    enabled: bool,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(Icon::new(icon).with_size(px(14.)))
        .action(Box::new(action))
        .disabled(!enabled)
}

pub(crate) fn from_new(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let Some(repo) = owner.read(cx).active_repo().cloned() else {
        return;
    };
    let Some((sha, name)) = repo.read(cx).new_branch_tip() else {
        return;
    };
    if window.has_active_dialog(cx) {
        return;
    }
    // The branch panel reads the repository. Do not call this from inside
    // that repository's update, or the read panics.
    let panel = repo.read(cx).branch_panel();
    panel.update(cx, |panel, cx| {
        panel.open_metadata(
            crate::branch_metadata::Kind::Create { tip: sha },
            name,
            crate::branch_panel::DialogSource::Sidebar,
            window,
            cx,
        );
    });
}

pub(crate) fn from_pull(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let Some(repo) = owner.read(cx).active_repo().cloned() else {
        return;
    };
    repo.update(cx, |view, cx| view.open_pull(window, cx));
}

pub(crate) fn from_push(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let Some(repo) = owner.read(cx).active_repo().cloned() else {
        return;
    };
    repo.update(cx, |view, cx| view.open_push(window, cx));
}

pub(crate) fn from_menu(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let Some((core, workspace, repo)) = owner.read(cx).active_pr_target(cx) else {
        return;
    };
    open(core, workspace, repo, window, cx);
}

pub(crate) fn from_preview(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let Some((core, workspace, repo)) = owner.read(cx).active_pr_target(cx) else {
        return;
    };
    crate::commit_explain::open_task(
        crate::history::Repository {
            core,
            workspace,
            repo,
        },
        gitwave_core::application::use_cases::ai_preview::AiTask::Pr { base: None },
        window,
        cx,
    );
}

fn open(
    core: gitwave_core::application::AppContext,
    workspace: String,
    repo: String,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let panel = cx.new(|cx| Draft::new(core, workspace, repo, window, cx));
    panel.update(cx, |draft, cx| draft.generate(window, cx));
    let first = std::cell::Cell::new(true);
    ui::open_dialog(window, cx, move |dialog, window, cx| {
        if first.replace(false) {
            let heading = panel.read(cx).heading.clone();
            heading.focus(window, cx);
        }
        let dismissed = panel.clone();
        ui::dialog_surface(
            cx,
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(|_, _, _| true)
                .on_close(move |_, _, cx| dismissed.update(cx, |draft, _| draft.closed = true)),
            window,
            text("title"),
            0.9,
            640.,
            panel.clone(),
        )
    });
}

struct Draft {
    core: gitwave_core::application::AppContext,
    workspace: String,
    repo: String,
    title: Entity<InputState>,
    body: Entity<TextareaState>,
    base: Entity<InputState>,
    heading: FocusHandle,
    generating: bool,
    generation: u64,
    generate_error: Option<String>,
    reviewing: bool,
    review_error: Option<String>,
    reviewed: Option<Target>,
    publishing: bool,
    published: Option<String>,
    closed: bool,
}

impl Draft {
    fn new(
        core: gitwave_core::application::AppContext,
        workspace: String,
        repo: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = cx.new(|cx| InputState::new(window, cx).placeholder(text("titlePlaceholder")));
        let body = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(6)
                .placeholder(text("bodyPlaceholder"))
        });
        let base = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&title, window, |_: &mut Self, _, _: &InputEvent, _, cx| {
            cx.notify()
        })
        .detach();
        cx.subscribe_in(&base, window, |_: &mut Self, _, _: &InputEvent, _, cx| {
            cx.notify()
        })
        .detach();
        Self {
            core,
            workspace,
            repo,
            title,
            body,
            base,
            heading: cx.focus_handle(),
            generating: false,
            generation: 0,
            generate_error: None,
            reviewing: false,
            review_error: None,
            reviewed: None,
            publishing: false,
            published: None,
            closed: false,
        }
    }

    fn generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.generating || self.publishing {
            return;
        }
        let runtime = match native_runtime::runtime() {
            Ok(runtime) => runtime,
            Err(error) => {
                self.generate_error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.generating = true;
        self.generation += 1;
        self.generate_error = None;
        let generation = self.generation;
        let core = self.core.clone();
        let workspace = self.workspace.clone();
        let language = Some(crate::preferences::ai_language().to_owned());
        let response = runtime.spawn(async move {
            generate_pr_description(&core, workspace, None, language)
                .await
                .map_err(|error| locale::app_error(&error))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            _ = cx.update(|window, cx| {
                _ = this.update(cx, |draft, cx| {
                    if draft.closed || draft.generation != generation {
                        return;
                    }
                    draft.generating = false;
                    match result {
                        Ok(Ok(outcome)) => {
                            let title = draft.title.read(cx).value().to_string();
                            let body = draft.body.read(cx).value().to_string();
                            if accept_suggestion(
                                draft.reviewed.is_some(),
                                draft.published.is_some(),
                                &title,
                                &body,
                            ) {
                                draft.title.update(cx, |input, cx| {
                                    input.set_value(outcome.title, window, cx);
                                });
                                draft.body.update(cx, |input, cx| {
                                    input.set_value(outcome.body, window, cx);
                                });
                            }
                        }
                        Ok(Err(error)) => draft.generate_error = Some(error),
                        Err(error) => draft.generate_error = Some(error.to_string()),
                    }
                    cx.notify();
                });
            });
        })
        .detach();
        cx.notify();
    }

    fn review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reviewing || self.publishing || self.generating || self.published.is_some() {
            return;
        }
        self.reviewing = true;
        self.review_error = None;
        self.reviewed = None;
        let core = self.core.clone();
        let workspace = self.workspace.clone();
        let repo_id = self.repo.clone();
        let task = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&core, &workspace, &repo_id)?;
            let repo = core.open_repo(&path)?;
            github_pr::target(&repo)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = cx.update(|window, cx| {
                _ = this.update(cx, |draft, cx| {
                    if draft.closed {
                        return;
                    }
                    draft.reviewing = false;
                    if draft.published.is_some() {
                        cx.notify();
                        return;
                    }
                    match result {
                        Ok(target) => {
                            let base = target.base.clone();
                            draft.base.update(cx, |input, cx| {
                                input.set_value(base, window, cx);
                            });
                            draft.reviewed = Some(target);
                        }
                        Err(error) => draft.review_error = Some(locale::app_error(&error)),
                    }
                    cx.notify();
                });
            });
        })
        .detach();
        cx.notify();
    }

    fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = &self.reviewed else {
            return;
        };
        let expected = Target {
            repository: current.repository.clone(),
            head: current.head.clone(),
            oid: current.oid.clone(),
            base: current.base.clone(),
        };
        let title = self.title.read(cx).value().to_string();
        let body = self.body.read(cx).value().to_string();
        let base = self.base.read(cx).value().to_string();
        if !can_create_pull_request(
            true,
            self.publishing,
            self.published.is_some(),
            self.generating,
            &title,
            &base,
            &expected.head,
        ) {
            return;
        }
        self.publishing = true;
        self.review_error = None;
        let core = self.core.clone();
        let workspace = self.workspace.clone();
        let repo_id = self.repo.clone();
        let task = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&core, &workspace, &repo_id)?;
            let repo = core.open_repo(&path)?;
            github_pr::create(&repo, &expected, &base, &title, &body)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |draft, cx| {
                if draft.closed {
                    return;
                }
                draft.publishing = false;
                match result {
                    Ok(url) => draft.published = Some(url),
                    Err(error) => draft.review_error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for Draft {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.title.read(cx).value().to_string();
        let body = self.body.read(cx).value().to_string();
        let base = self.base.read(cx).value().to_string();
        let head = self
            .reviewed
            .as_ref()
            .map(|target| target.head.clone())
            .unwrap_or_default();
        let can_publish = can_create_pull_request(
            self.reviewed.is_some(),
            self.publishing,
            self.published.is_some(),
            self.generating,
            &title,
            &base,
            &head,
        );
        let can_review =
            !self.reviewing && !self.publishing && !self.generating && self.published.is_none();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(text("description")),
            )
            .child(
                Input::new(&self.title)
                    .aria_label(text("titleLabel"))
                    .disabled(self.generating),
            )
            .child(
                Textarea::new(&self.body)
                    .aria_label(text("descriptionMarkdown"))
                    .h(px(140.))
                    .disabled(self.generating),
            )
            .when(self.generating, |column| {
                column.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(crate::palette::text_muted()))
                        .child(text("generating")),
                )
            })
            .when_some(self.generate_error.clone(), |column, error| {
                column.child(note(error, 0xff383c))
            })
            .child(self.copy_actions(cx, &title, &body))
            .child(div().flex().gap_2().child(ui::button(
                cx,
                text("review"),
                can_review,
                cx.listener(|draft, _, window, cx| draft.review(window, cx)),
            )))
            .when_some(self.review_error.clone(), |column, error| {
                column.child(note(error, 0xff383c))
            })
            .when(
                self.reviewed.is_some() && self.published.is_none(),
                |column| {
                    let publishing = self.publishing;
                    let target = self.reviewed.as_ref().expect("reviewed target");
                    let summary = format!(
                        "{} · {} ({}) → {}",
                        target.repository,
                        target.head,
                        crate::blame::short_sha(&target.oid),
                        base
                    );
                    column
                        .child(note(summary, crate::palette::text_secondary()))
                        .child(
                            Input::new(&self.base)
                                .aria_label(text("base"))
                                .disabled(publishing),
                        )
                        .child(ui::primary(
                            cx,
                            ui::button(
                                cx,
                                text("publish"),
                                can_publish,
                                cx.listener(|draft, _, window, cx| draft.publish(window, cx)),
                            ),
                        ))
                },
            )
            .when_some(self.published.clone(), |column, url| {
                column.child(note(url, crate::palette::text_primary()))
            })
    }
}

fn copy_payload(title: &str, body: &str) -> String {
    format!("{title}\n\n{body}").trim().to_owned()
}

fn can_copy(generating: bool, text: &str) -> bool {
    !generating && !text.trim().is_empty()
}

impl Draft {
    fn copy_actions(&self, cx: &mut Context<Self>, title: &str, body: &str) -> Div {
        let title_value = title.to_owned();
        let body_value = body.to_owned();
        let all = copy_payload(title, body);
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(ui::button(
                cx,
                locale::commit_message("action", "copyTitle"),
                can_copy(self.generating, title),
                cx.listener(move |_, _, _, cx| {
                    copy_pr(text("titleLabel"), title_value.clone(), cx);
                }),
            ))
            .child(ui::button(
                cx,
                locale::commit_message("action", "copyDescription"),
                can_copy(self.generating, body),
                cx.listener(move |_, _, _, cx| {
                    copy_pr(text("descriptionLabel"), body_value.clone(), cx);
                }),
            ))
            .child(ui::button(
                cx,
                locale::commit_message("action", "copyAll"),
                can_copy(self.generating, &all),
                cx.listener(move |_, _, _, cx| copy_pr(text("allLabel"), all.clone(), cx)),
            ))
    }
}

fn copy_pr(label: &'static str, value: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
    let clipboard = cx.read_from_clipboard_async();
    cx.spawn(async move |cx| {
        let copied = clipboard
            .await
            .ok()
            .flatten()
            .and_then(|item| item.text())
            .as_deref()
            == Some(value.as_str());
        let message = if copied {
            text("copied").replace("{{label}}", label)
        } else {
            text("clipboardUnavailable").to_owned()
        };
        cx.update(|cx| crate::status::notice(message, copied, cx));
    })
    .detach();
}

fn accept_suggestion(reviewed: bool, published: bool, title: &str, body: &str) -> bool {
    !reviewed && !published && title.trim().is_empty() && body.trim().is_empty()
}

fn can_create_pull_request(
    reviewed: bool,
    publishing: bool,
    published: bool,
    generating: bool,
    title: &str,
    base: &str,
    head: &str,
) -> bool {
    reviewed
        && !publishing
        && !published
        && !generating
        && !title.trim().is_empty()
        && !base.trim().is_empty()
        && base != head
}

fn note(text: String, color: u32) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(rgb(color))
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::{
        MenuAvailability, OpenPr, OpenPrPreview, accept_suggestion, can_copy,
        can_create_pull_request, copy_payload, native_menu,
    };
    use gpui_kit::MenuItem;

    #[test]
    fn native_pr_actions_follow_pr_availability_independently_of_sync() {
        for pr in [false, true] {
            let menu = native_menu(MenuAvailability {
                pr,
                ..MenuAvailability::default()
            });
            assert_eq!(menu.items.len(), 5);
            for (index, item) in menu.items.iter().enumerate() {
                let MenuItem::Action {
                    disabled, action, ..
                } = item
                else {
                    panic!("expected a Branch menu action");
                };
                assert_eq!(*disabled, index < 3 || !pr);
                assert_eq!(action.as_any().is::<OpenPrPreview>(), index == 3 && pr);
                assert_eq!(action.as_any().is::<OpenPr>(), index == 4 && pr);
            }
        }
    }

    #[test]
    fn a_late_suggestion_does_not_replace_an_edited_reviewed_or_published_draft() {
        assert!(accept_suggestion(false, false, "", ""));
        assert!(accept_suggestion(false, false, "  ", "\n"));
        assert!(!accept_suggestion(false, false, "kept", ""));
        assert!(!accept_suggestion(false, false, "", "kept"));
        assert!(!accept_suggestion(true, false, "", ""));
        assert!(!accept_suggestion(false, true, "", ""));
    }

    #[test]
    fn create_stays_off_after_success_and_while_a_suggestion_is_in_flight() {
        assert!(can_create_pull_request(
            true, false, false, false, "title", "main", "feature"
        ));
        assert!(!can_create_pull_request(
            true, false, true, false, "title", "main", "feature"
        ));
        assert!(!can_create_pull_request(
            true, true, false, false, "title", "main", "feature"
        ));
        assert!(!can_create_pull_request(
            true, false, false, true, "title", "main", "feature"
        ));
        assert!(!can_create_pull_request(
            true, false, false, false, "title", "feature", "feature"
        ));
        assert!(!can_create_pull_request(
            false, false, false, false, "title", "main", "feature"
        ));
    }

    #[test]
    fn copy_uses_the_filled_fields_and_stays_off_while_generating() {
        assert_eq!(copy_payload("Title", "Body"), "Title\n\nBody");
        assert_eq!(copy_payload("Title", ""), "Title");
        assert_eq!(copy_payload("", "Body"), "Body");
        assert_eq!(copy_payload("  ", "\n"), "");
        assert!(can_copy(false, "Title"));
        assert!(!can_copy(true, "Title"));
        assert!(!can_copy(false, "  "));
        assert!(can_copy(false, &copy_payload("Title", "")));
        assert!(!can_copy(false, &copy_payload("", "")));
    }
}
