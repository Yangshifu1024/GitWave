//! Confirm deletion of a selected History reference.
use crate::{
    history::Repository,
    locale,
    repository::RepoView,
    status,
    ui::{self, ref_dialog_footer, ref_dialog_heading, ref_dialog_shell},
};
use gitwave_core::{
    application::{
        branch_delete::{DeletePlan, delete_prepared as delete_branch, prepare_delete_at_tip},
        tag_management::{TagPlan, delete_prepared as delete_tag, prepare_tags},
        use_cases::AppContext,
    },
    domain::{
        error::{AppError, Result},
        error_codes::git::{DELETE_CHANGED, TAG_CHANGED},
    },
};
use gpui_kit::{
    component::{WindowExt, dialog::DialogButtonProps},
    prelude::*,
    *,
};

pub(crate) enum Plan {
    LocalBranch(DeletePlan),
    Tag { snapshot: TagPlan, name: String },
}

pub(crate) enum Kind {
    LocalBranch,
    Tag,
}

impl Kind {
    pub(crate) fn prepare(self, target: &Repository, name: String, tip: &str) -> Result<Plan> {
        let Repository {
            core,
            workspace,
            repo,
        } = target;
        match self {
            Self::LocalBranch => {
                prepare_delete_at_tip(core, workspace, repo, &name, tip).map(Plan::LocalBranch)
            }
            Self::Tag => {
                let snapshot = prepare_tags(core, workspace, repo, tip)?;
                if snapshot.tags().iter().any(|tag| tag.name == name) {
                    Ok(Plan::Tag { snapshot, name })
                } else {
                    Err(AppError::version_conflict(
                        TAG_CHANGED,
                        "The displayed tag changed. Select the tag again.",
                    ))
                }
            }
        }
    }
}

impl Plan {
    fn execute(&mut self, core: &AppContext) -> Result<()> {
        match self {
            Self::LocalBranch(plan) => delete_branch(core, plan),
            Self::Tag { snapshot, name } => delete_tag(core, snapshot, name),
        }
    }

    fn title(&self) -> &'static str {
        match self {
            Self::LocalBranch(_) => locale::branches("deleteDialog.title"),
            Self::Tag { .. } => locale::tag_delete("title"),
        }
    }

    fn description(&self) -> String {
        match self {
            Self::LocalBranch(_) => locale::branches("deleteDialog.description").into(),
            Self::Tag { name, .. } => {
                locale::interpolate(locale::tag_delete("description"), |key| {
                    (key == "name").then_some(name.as_str())
                })
            }
        }
    }

    fn success_message(&self) -> String {
        match self {
            Self::LocalBranch(plan) => {
                locale::branch_message("deleteDialog.deleted", &[("name", plan.local_name())])
            }
            Self::Tag { name, .. } => locale::interpolate(locale::tag_delete("deleted"), |key| {
                (key == "name").then_some(name.as_str())
            }),
        }
    }
}

struct Confirmation {
    owner: WeakEntity<RepoView>,
    target: Repository,
    plan: Option<Plan>,
    open: bool,
}

impl Confirmation {
    fn can_confirm(&self, cx: &App) -> bool {
        self.open
            && self.plan.is_some()
            && self.owner.upgrade().is_some_and(|owner| {
                let owner = owner.read(cx);
                owner.shows_history() && owner.can_save_stash(cx)
            })
    }

    fn close(&mut self) {
        self.open = false;
        self.plan = None;
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_confirm(cx)
            || !self
                .owner
                .update(cx, |owner, cx| owner.begin_branch_metadata(cx))
                .unwrap_or(false)
        {
            return;
        }
        let mut plan = self.plan.take().expect("prepared ref deletion");
        let core = self.target.core.clone();
        let owner = self.owner.clone();
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            let result = plan.execute(&core);
            (result, plan)
        });
        cx.spawn_in(window, async move |form, cx| {
            let (result, plan) = task.await;
            let notice = match &result {
                Ok(()) => plan.success_message(),
                Err(error) => locale::app_error(error),
            };
            let refresh_branches = result.is_ok() && matches!(plan, Plan::LocalBranch(_));
            let active = owner
                .update(cx, |owner, cx| {
                    owner.finish_branch_metadata(result.is_ok(), cx);
                    if refresh_branches {
                        owner
                            .branch_panel()
                            .update(cx, |panel, cx| panel.refresh(cx));
                    }
                    owner.is_active()
                })
                .unwrap_or(false);
            _ = form.update_in(cx, |form, window, cx| {
                if form.open {
                    if result.is_ok()
                        || result.as_ref().is_err_and(|error| {
                            matches!(error.code(), TAG_CHANGED | DELETE_CHANGED)
                        })
                    {
                        form.close();
                        window.close_dialog(cx);
                    } else {
                        form.plan = Some(plan);
                    }
                    cx.notify();
                }
            });
            if active {
                _ = cx.update(|_, cx| status::notice(notice, result.is_ok(), cx));
            }
        })
        .detach();
    }
}

pub(crate) fn open(
    owner: Entity<RepoView>,
    target: Repository,
    plan: Plan,
    window: &mut Window,
    cx: &mut App,
) {
    let title = plan.title();
    let description = plan.description();
    let title_focus = cx.focus_handle();
    let initial = title_focus.clone();
    let cancel = cx.focus_handle();
    let close = cx.focus_handle();
    let confirm = cx.focus_handle();
    let form = cx.new(|cx| {
        cx.observe_in(
            &owner,
            window,
            |form: &mut Confirmation, owner, window, cx| {
                if form.open && !owner.read(cx).shows_history() {
                    form.close();
                    window.close_dialog(cx);
                }
                cx.notify();
            },
        )
        .detach();
        Confirmation {
            owner: owner.downgrade(),
            target,
            plan: Some(plan),
            open: true,
        }
    });
    window.open_dialog(cx, move |dialog, window, cx| {
        let enter = form.clone();
        let dismiss = form.clone();
        let cancel_form = form.clone();
        let confirm_form = form.clone();
        let (cancel, close, confirm) = (cancel.clone(), close.clone(), confirm.clone());
        let enabled = form.read(cx).can_confirm(cx);
        ref_dialog_shell(dialog, window)
            .title(ref_dialog_heading(
                "history-ref-delete-title",
                title,
                &title_focus,
                &close,
            ))
            .button_props(DialogButtonProps::default().on_ok({
                let (cancel, close, confirm) = (cancel.clone(), close.clone(), confirm.clone());
                move |_, window, cx| {
                    if confirm.is_focused(window) {
                        enter.update(cx, |form, cx| form.submit(window, cx));
                        false
                    } else {
                        cancel.is_focused(window) || close.is_focused(window)
                    }
                }
            }))
            .on_close(move |_, _, cx| dismiss.update(cx, |form, _| form.close()))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(0x535359))
                    .child(description.clone()),
            )
            .footer(ref_dialog_footer(
                ui::button(locale::branches("cancel"), true, move |_, window, cx| {
                    cancel_form.update(cx, |form, _| form.close());
                    window.close_dialog(cx);
                })
                .track_focus(&cancel),
                ui::danger(ui::button(
                    locale::branches("delete"),
                    enabled,
                    move |_, window, cx| {
                        confirm_form.update(cx, |form, cx| form.submit(window, cx));
                    },
                ))
                .track_focus(&confirm),
            ))
    });
    initial.focus(window, cx);
}
