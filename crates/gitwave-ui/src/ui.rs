use std::cell::Cell;

use gitwave_core::{application::branch_checkout::CheckoutBlock, domain::error::AppError};
use nsh_base::{CheckboxElement, SelectElement, button, theme};
use nsh_core::prelude::*;

pub(crate) fn segments<T: Copy + 'static, const N: usize>(
    choices: [(T, &'static str); N],
    label: impl Fn(&str) -> String + Copy + 'static,
    selected: impl Fn(T) -> bool + Copy + 'static,
    disabled: impl Fn(T) -> bool + Copy + 'static,
    select: impl Fn(T) + Copy + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .self_start()
        .app_class("rounded-md border border-border bg-popover p-0.5")
        .children(choices.map(|(value, name)| {
            button()
                .app_class(
                    "h-7 flex-row items-center justify-center rounded-sm px-3 hover:bg-background \
                     selected:bg-sidebar-selection focus-visible:border-ring disabled:opacity-40",
                )
                .selected(move || selected(value))
                .disabled(move || disabled(value))
                .child(text(move || label(name)))
                .on_press(move || select(value))
        }))
}

pub(crate) fn select(
    placeholder: impl IntoReactive<SharedString>,
    title: impl Fn() -> Option<SharedString> + 'static,
) -> SelectElement {
    let placeholder = placeholder.into_reactive();
    let accessible_label = placeholder.clone().map(Some);
    nsh_base::select()
        .placeholder(accessible_label.clone())
        .accessibility_label(accessible_label)
        .trigger(
            view()
                .app_class("flex-row items-center justify-between gap-2 rounded-md border border-input px-2 py-1")
                .child(text(move || title().unwrap_or_else(|| placeholder.get())))
                .child(text("▾")),
        )
        .popup_class("rounded-md border border-border bg-popover text-popover-foreground shadow-md")
        .item_class("px-2 py-1 focus:bg-accent focus:text-accent-foreground")
}

pub(crate) fn checkbox(
    label: impl IntoReactive<SharedString>,
    checked: impl Fn() -> bool + Copy + 'static,
    change: impl Fn(bool) + 'static,
) -> CheckboxElement {
    nsh_base::checkbox()
        .checked(checked)
        .on_change(move |value: &bool| change(*value))
        .flex_row()
        .items_center()
        .gap_2()
        .indicator_style(|style| {
            style
                .size(px(16.0))
                .rounded(px(4.0))
                .border_1()
                .items_center()
                .justify_center()
        })
        .indicator_class("border-input checked:bg-primary checked:border-primary")
        .indicator(
            text("✓")
                .text_xs()
                .text_color(move || theme().primary_foreground)
                .style_when(move || !checked(), |style| style.opacity(0.0)),
        )
        .child(text(label))
}

pub(crate) fn dialog_body(content: impl IntoElement, width: f32) -> impl IntoElement {
    dialog_surface(content, width, true)
}

pub(crate) fn dialog_body_with_focused_content(
    content: impl IntoElement,
    width: f32,
) -> impl IntoElement {
    dialog_surface(content, width, false)
}

fn dialog_surface(
    content: impl IntoElement,
    width: f32,
    focus_container: bool,
) -> impl IntoElement {
    let focus = element_ref();
    let first_layout = Cell::new(true);
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .p_4()
        .bg(rgba(0x0000_0066))
        .child(
            view()
                .w(px(width))
                .max_w(relative(1.0))
                .focusable(focus_container)
                .element_ref(&focus)
                .on_layout(move |_: &Bounds<Points>| {
                    if focus_container && first_layout.replace(false) {
                        focus.focus();
                    }
                })
                .app_class("rounded-lg border border-border shadow-lg")
                .bg(move || theme().background)
                .text_color(move || theme().foreground)
                .child(content),
        )
}

pub(crate) fn confirm(
    message: String,
    action: impl IntoReactive<SharedString>,
    accept: impl Fn() + 'static,
    cancel: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .gap_2()
        .p_2()
        .app_class("rounded-md border border-border")
        .child(text(message))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(button().child(text(action)).on_press(accept))
                .child(
                    button()
                        .child(text(|| nsh_core::t!("common.cancel")))
                        .on_press(cancel),
                ),
        )
}

pub(crate) fn spawn_for(owner: Owner, task: impl std::future::Future<Output = ()> + 'static) {
    // A dialog can close while Git is still running. The workbench owns the
    // completion so it can release the repository write gate and report errors.
    owner.run(|| {
        spawn(task);
    });
}

pub(crate) fn checkout_blocked(reason: CheckoutBlock) -> AppError {
    let message = match reason {
        CheckoutBlock::Merge => "Finish or abort the merge first.".into(),
        CheckoutBlock::Rebase => "Finish or abort the rebase first.".into(),
        CheckoutBlock::Worktree(name) => format!("Branch is checked out in worktree {name}."),
        CheckoutBlock::Unmerged => "Resolve the conflicting files first.".into(),
        CheckoutBlock::Operation => "Finish the current Git operation first.".into(),
    };
    AppError::unknown("git.branch.checkout_blocked", message)
}
