use std::cell::Cell;

use gitwave_core::{application::branch_checkout::CheckoutBlock, domain::error::AppError};
use nsh_base::{ButtonElement, CheckboxElement, SelectElement, button, theme};
use nsh_core::prelude::*;

pub(crate) fn theme_class(
    neutral: &'static str,
    radix: &'static str,
) -> impl Fn() -> Option<SharedString> + Copy + 'static {
    let uses_radix = crate::appearance::uses_radix();
    move || Some(if uses_radix() { radix } else { neutral }.into())
}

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
        .app_class(theme_class(
            "rounded-(--radius) border border-border bg-popover p-0.5",
            "rounded-(--radius) border border-border bg-muted p-0.5",
        ))
        .children(choices.map(|(value, name)| {
            button()
                .app_class(theme_class(
                    "h-7 flex-row items-center justify-center rounded-sm px-3 hover:bg-background \
                     selected:bg-row-selection selected:hover:bg-row-selection focus-visible:border-ring disabled:opacity-40",
                    "h-7 flex-row items-center justify-center rounded-[5px] px-3 hover:bg-accent \
                     selected:bg-segment-selected selected:hover:bg-segment-selected selected:shadow-sm \
                     selected:outline selected:outline-border selected:outline-offset-[-1px] \
                     focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] disabled:opacity-40",
                ))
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
    select_with_trigger(
        placeholder,
        title,
        "flex-row items-center justify-between gap-2 rounded-md border border-input px-2 py-1",
        "flex-row items-center justify-between gap-2 rounded-[6px] border border-input bg-card px-2 py-1 \
         hover:border-ring focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] \
         disabled:bg-muted disabled:text-muted-foreground",
    )
}

pub(crate) fn dialog_select(
    placeholder: impl IntoReactive<SharedString>,
    title: impl Fn() -> Option<SharedString> + 'static,
) -> SelectElement {
    select_with_trigger(
        placeholder,
        title,
        "min-h-9 flex-row items-center justify-between gap-2 rounded-md border border-input bg-background px-2.5 py-1.5 text-[13px]",
        "min-h-9 flex-row items-center justify-between gap-2 rounded-[6px] border border-input bg-card px-2.5 py-1.5 text-[13px] \
         hover:border-ring focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] \
         disabled:bg-muted disabled:text-muted-foreground",
    )
}

fn select_with_trigger(
    placeholder: impl IntoReactive<SharedString>,
    title: impl Fn() -> Option<SharedString> + 'static,
    trigger_class: &'static str,
    radix_trigger_class: &'static str,
) -> SelectElement {
    let placeholder = placeholder.into_reactive();
    let accessible_label = placeholder.clone().map(Some);
    nsh_base::select()
        .placeholder(accessible_label.clone())
        .accessibility_label(accessible_label)
        .trigger(
            view()
                .app_class(theme_class(trigger_class, radix_trigger_class))
                .child(text(move || title().unwrap_or_else(|| placeholder.get())))
                .child(crate::chrome::icon(crate::chrome::glyph::CHEVRON, 12.0)),
        )
        .popup_class(theme_class(
            "rounded-(--radius) border border-border bg-popover text-popover-foreground shadow-md",
            "rounded-(--radius) border border-border bg-popover text-popover-foreground shadow-lg",
        ))
        .item_class(theme_class(
            "px-2 py-1 focus:bg-accent focus:text-accent-foreground",
            "px-2 py-1 selected:bg-row-selection selected:text-accent-text focus:bg-primary focus:text-primary-foreground",
        ))
}

pub(crate) fn checkbox(
    label: impl IntoReactive<SharedString>,
    checked: impl Fn() -> bool + Copy + 'static,
    change: impl Fn(bool) + 'static,
) -> CheckboxElement {
    nsh_base::checkbox()
        .app_class(theme_class(
            "",
            "group rounded-sm focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-2 disabled:text-muted-foreground",
        ))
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
        .indicator_class(theme_class(
            "border-input checked:bg-primary checked:border-primary",
            "border-input bg-card checked:bg-primary checked:border-primary group-hover:border-ring \
             disabled:bg-muted disabled:border-border",
        ))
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

pub(crate) fn dialog() -> nsh_core::element::Dialog {
    // Let on_cancel decide whether to dismiss a dialog or keep it open.
    nsh_base::dialog()
        .animation(ModalAnimation::Fade)
        .close_on_escape(false)
}

pub(crate) fn titled_dialog(
    title: impl IntoReactive<SharedString> + Clone,
    close: impl Fn() + Clone + 'static,
    width: f32,
    build: impl FnOnce(View) -> View,
) -> nsh_core::element::Dialog {
    dialog()
        .label(title.clone())
        .on_cancel(close.clone())
        .child(dialog_body(
            build(view().p_4().gap_3().child(dialog_heading(title, close))),
            width,
        ))
}

pub(crate) fn dialog_heading(
    title: impl IntoReactive<SharedString>,
    close: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_3()
        .flex_none()
        .child(
            text(title)
                .app_class("flex-1 min-w-0 text-[15.5px] leading-6 font-medium"),
        )
        .child(
            button()
                .app_class(theme_class(
                    "size-6 shrink-0 flex-row items-center justify-center rounded-full bg-accent/50 text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:border focus-visible:border-ring",
                    "size-6 shrink-0 flex-row items-center justify-center rounded-[4px] text-muted-foreground hover:bg-accent hover:text-foreground \
                     active:bg-row-selection focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px]",
                ))
                .accessibility_label(|| Some(nsh_core::t!("common.close").into()))
                .child(crate::chrome::icon(crate::chrome::glyph::CLOSE, 14.0))
                .on_press(close),
        )
}

pub(crate) fn dialog_label(label: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(label).app_class("text-[12px] text-muted-foreground")
}

pub(crate) fn dialog_description(description: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(description).app_class("text-sm leading-5 text-muted-foreground")
}

pub(crate) fn dialog_error(message: impl Into<SharedString>) -> impl IntoElement {
    text(message.into())
        .select_text()
        .app_class("rounded-md border border-destructive/30 bg-popover px-2.5 py-2 text-[12px] text-destructive")
}

pub(crate) fn dialog_field(
    label: impl IntoReactive<SharedString>,
    control: impl IntoElement,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(view().w(px(72.0)).flex_none().child(dialog_label(label)))
        .child(view().flex_1().min_w(px(0.0)).child(control))
}

pub(crate) fn dialog_input() -> nsh_core::element::Input {
    nsh_core::element::input().app_class(theme_class(
        "min-h-9 rounded-md border border-input bg-background px-2 py-1.5 text-[13px] focus:border-ring",
        "min-h-9 rounded-[6px] border border-input bg-background px-2 py-1.5 text-[13px] \
         focus:outline-2 focus:outline-ring focus:outline-offset-[-1px]",
    ))
}

pub(crate) fn dialog_actions() -> View {
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap_2()
        .flex_none()
}

pub(crate) fn dialog_secondary() -> ButtonElement {
    button().app_class(theme_class(
        "h-7 shrink-0 flex-row items-center justify-center rounded-md border border-input bg-background px-3 text-xs text-foreground hover:bg-accent focus-visible:border-ring disabled:opacity-45",
        "h-7 shrink-0 flex-row items-center justify-center rounded-[4px] border border-input \
         bg-card px-3 text-xs font-medium text-card-foreground hover:border-ring active:bg-accent \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] \
         disabled:border-border disabled:bg-muted disabled:text-muted-foreground",
    ))
}

pub(crate) fn dialog_cancel() -> ButtonElement {
    dialog_secondary().child(text(|| nsh_core::t!("common.cancel")))
}

pub(crate) fn dialog_close() -> ButtonElement {
    dialog_secondary().child(text(|| nsh_core::t!("common.close")))
}

pub(crate) fn dialog_primary() -> ButtonElement {
    button().app_class(theme_class(
        "h-7 shrink-0 flex-row items-center justify-center rounded-md border border-transparent bg-primary px-3 text-xs font-medium text-primary-foreground hover:bg-primary/90 focus-visible:border-ring disabled:opacity-45",
        "h-7 shrink-0 flex-row items-center justify-center rounded-[4px] border border-transparent \
         bg-primary px-3 text-xs font-medium text-primary-foreground hover:bg-primary-hover \
         active:bg-primary-hover active:opacity-90 \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-2 \
         disabled:bg-muted disabled:text-muted-foreground",
    ))
}

pub(crate) fn dialog_danger() -> ButtonElement {
    button().app_class(theme_class(
        "h-7 shrink-0 flex-row items-center justify-center rounded-md border border-transparent bg-destructive px-3 text-xs font-medium text-background hover:bg-destructive/90 focus-visible:border-ring disabled:opacity-45",
        "h-7 shrink-0 flex-row items-center justify-center rounded-[4px] border border-transparent \
         bg-destructive-solid px-3 text-xs font-medium text-destructive-foreground hover:bg-destructive-hover \
         active:bg-destructive-hover active:opacity-90 \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-2 \
         disabled:bg-muted disabled:text-muted-foreground",
    ))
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
        .app_class(theme_class("bg-foreground/40 dark:bg-background/60", "bg-overlay"))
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
                .app_class(theme_class(
                    "rounded-(--radius) border border-border bg-popover text-popover-foreground shadow-lg",
                    "rounded-(--radius) border border-border bg-popover text-popover-foreground \
                     shadow-[0_12px_60px_#0003,0_16px_36px_-20px_#0006] \
                     dark:shadow-[0_12px_60px_#0008,0_16px_36px_-20px_#000b]",
                ))
                .child(content),
        )
}

pub(crate) fn confirm(
    message: String,
    action: impl IntoReactive<SharedString>,
    destructive: bool,
    accept: impl Fn() + 'static,
    cancel: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .gap_3()
        .p_3()
        .app_class("rounded-md border border-border bg-background")
        .child(text(message))
        .child(
            dialog_actions()
                .child(dialog_cancel().on_press(cancel))
                .child(
                    if destructive {
                        dialog_danger()
                    } else {
                        dialog_primary()
                    }
                    .child(text(action))
                    .on_press(accept),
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
