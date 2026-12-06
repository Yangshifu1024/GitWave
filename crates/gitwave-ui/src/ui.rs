use std::cell::Cell;

pub(crate) use gitwave_core::application::desktop_services::references::checkout_blocked;
use nsh_base::{ButtonElement, CheckboxElement, SelectElement, button, theme};
use nsh_core::prelude::*;

pub(crate) fn theme_class(
    neutral: &'static str,
    radix: &'static str,
) -> impl Fn() -> Option<SharedString> + Copy + 'static {
    let uses_radix = crate::appearance::uses_radix();
    move || Some(if uses_radix() { radix } else { neutral }.into())
}

pub(crate) fn style_class(
    neutral: &'static str,
    radix: &'static str,
    neutral_glass: &'static str,
    radix_glass: &'static str,
) -> impl Fn() -> Option<SharedString> + Copy + 'static {
    let uses_radix = crate::appearance::uses_radix();
    let uses_glass = crate::appearance::uses_glass();
    move || {
        Some(
            match (uses_radix(), uses_glass()) {
                (false, false) => neutral,
                (true, false) => radix,
                (false, true) => neutral_glass,
                (true, true) => radix_glass,
            }
            .into(),
        )
    }
}

pub(crate) fn glass_class(
    plain: &'static str,
    glass: &'static str,
) -> impl Fn() -> Option<SharedString> + Copy + 'static {
    let uses_glass = crate::appearance::uses_glass();
    move || Some(if uses_glass() { glass } else { plain }.into())
}

pub(crate) fn liquid_orbs() -> View {
    view()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .pointer_events(nsh_core::PointerEvents::None)
        .child(
            frost_layer("bg-radial from-workbench-liquid-orb-blue to-transparent to-68%")
                .left(px(-80.0))
                .top(px(-60.0))
                .w(px(720.0))
                .h(px(560.0)),
        )
        .child(
            frost_layer("bg-radial from-workbench-liquid-orb-violet to-transparent to-70%")
                .right(px(-40.0))
                .top(px(-120.0))
                .w(px(640.0))
                .h(px(420.0)),
        )
        .child(
            frost_layer("bg-radial from-workbench-liquid-orb-rose to-transparent to-72%")
                .left(px(-20.0))
                .bottom(px(-40.0))
                .w(px(680.0))
                .h(px(520.0)),
        )
        .child(
            frost_layer("bg-radial from-workbench-liquid-orb-amber to-transparent to-70%")
                .right(px(40.0))
                .bottom(px(20.0))
                .w(px(520.0))
                .h(px(420.0)),
        )
}

pub(crate) fn frost_layer(class: &'static str) -> View {
    view()
        .absolute()
        .pointer_events(nsh_core::PointerEvents::None)
        .app_class(class)
}

pub(crate) fn segments<T: Copy + 'static, const N: usize>(
    choices: [(T, &'static str); N],
    label: impl Fn(&str) -> String + Copy + 'static,
    selected: impl Fn(T) -> bool + Copy + 'static,
    disabled: impl Fn(T) -> bool + Copy + 'static,
    select: impl Fn(T) + Copy + 'static,
) -> View {
    view()
        .flex_row()
        .items_center()
        .self_start()
        .app_class(style_class(
            "rounded-(--radius) border border-border bg-popover p-0.5",
            "rounded-(--radius) border border-border bg-muted p-0.5",
            "rounded-(--radius) border border-workbench-glass-border bg-workbench-glass-control p-0.5",
            "rounded-(--radius) border border-workbench-glass-border bg-workbench-glass-control p-0.5",
        ))
        .children(choices.map(|(value, name)| {
            button()
                .app_class(style_class(
                    "cursor-pointer disabled:cursor-default h-7 flex-row items-center justify-center rounded-sm px-3 hover:bg-background \
                     selected:bg-row-selection selected:hover:bg-row-selection focus-visible:border-ring disabled:opacity-40",
                    "cursor-pointer disabled:cursor-default h-7 flex-row items-center justify-center rounded-[5px] px-3 hover:bg-accent \
                     selected:bg-segment-selected selected:hover:bg-segment-selected selected:shadow-sm \
                     selected:outline selected:outline-border selected:outline-offset-[-1px] \
                     focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] disabled:opacity-40",
                    "cursor-pointer disabled:cursor-default h-7 flex-row items-center justify-center rounded-sm px-3 hover:bg-workbench-glass-control-hover \
                     selected:bg-row-selection selected:hover:bg-row-selection selected:shadow-sm \
                     selected:outline selected:outline-workbench-glass-border selected:outline-offset-[-1px] \
                     focus-visible:border-ring disabled:opacity-40",
                    "cursor-pointer disabled:cursor-default h-7 flex-row items-center justify-center rounded-[5px] px-3 hover:bg-workbench-glass-control-hover \
                     selected:bg-row-selection selected:text-accent-text selected:shadow-sm \
                     selected:outline selected:outline-workbench-glass-border selected:outline-offset-[-1px] \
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
        "cursor-pointer disabled:cursor-default flex-row items-center justify-between gap-2 rounded-md border border-input px-2 py-1",
        "cursor-pointer disabled:cursor-default flex-row items-center justify-between gap-2 rounded-[6px] border border-input bg-card px-2 py-1 \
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
        "cursor-pointer disabled:cursor-default min-h-9 flex-row items-center justify-between gap-2 rounded-md border border-input bg-background px-2.5 py-1.5 text-[13px]",
        "cursor-pointer disabled:cursor-default min-h-9 flex-row items-center justify-between gap-2 rounded-[6px] border border-input bg-card px-2.5 py-1.5 text-[13px] \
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
        .popup_class(style_class(
            "rounded-(--radius) border border-border bg-popover text-popover-foreground shadow-md",
            "rounded-(--radius) border border-border bg-popover text-popover-foreground shadow-lg",
            "rounded-(--radius) border border-workbench-glass-border bg-workbench-glass-popover text-popover-foreground shadow-lg backdrop-blur-lg",
            "rounded-(--radius) border border-workbench-glass-border bg-workbench-glass-popover text-popover-foreground shadow-lg backdrop-blur-lg",
        ))
        .item_class(theme_class(
            "cursor-pointer disabled:cursor-default px-2 py-1 focus:bg-accent focus:text-accent-foreground",
            "cursor-pointer disabled:cursor-default px-2 py-1 selected:bg-row-selection selected:text-accent-text focus:bg-primary focus:text-primary-foreground",
        ))
}

pub(crate) fn checkbox(
    label: impl IntoReactive<SharedString>,
    checked: impl Fn() -> bool + Copy + 'static,
    change: impl Fn(bool) + 'static,
) -> CheckboxElement {
    nsh_base::checkbox()
        .app_class(theme_class(
            "cursor-pointer disabled:cursor-default",
            "group cursor-pointer disabled:cursor-default rounded-sm focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-2 disabled:text-muted-foreground",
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
            crate::chrome::icon(crate::chrome::glyph::CHECK, 12.0)
                .text_color(move || theme().primary_foreground)
                .style_when(move || !checked(), |style| style.opacity(0.0)),
        )
        .child(text(label))
}

pub(crate) fn dialog_body(content: impl IntoElement, width: f32) -> impl IntoElement {
    dialog_surface(content, width, None, true, None, None)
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
        .child(dialog_body_with_backdrop(
            build(view().p_4().gap_3().child(dialog_heading_with_close(
                title,
                close.clone(),
                false,
            ))),
            width,
            true,
            close,
        ))
}

pub(crate) fn dialog_heading(
    title: impl IntoReactive<SharedString>,
    close: impl Fn() + 'static,
) -> impl IntoElement {
    dialog_header(title, close, false, false)
}

pub(crate) fn dialog_heading_with_close(
    title: impl IntoReactive<SharedString>,
    close: impl Fn() + 'static,
    disabled: impl IntoReactive<bool>,
) -> impl IntoElement {
    dialog_header(title, close, disabled, true)
}

fn dialog_header(
    title: impl IntoReactive<SharedString>,
    close: impl Fn() + 'static,
    disabled: impl IntoReactive<bool>,
    round_close: bool,
) -> impl IntoElement {
    let neutral_close = "cursor-pointer disabled:cursor-default size-6 shrink-0 flex-row items-center justify-center rounded-full bg-accent/50 text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:border focus-visible:border-ring";
    let radix_close = if round_close {
        "cursor-pointer disabled:cursor-default size-6 shrink-0 flex-row items-center justify-center rounded-full bg-accent/50 text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px]"
    } else {
        "cursor-pointer disabled:cursor-default size-6 shrink-0 flex-row items-center justify-center rounded-[4px] text-muted-foreground hover:bg-accent hover:text-foreground \
         active:bg-row-selection focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px]"
    };
    view()
        .flex_row()
        .items_center()
        .gap_3()
        .flex_none()
        .child(text(title).app_class("flex-1 min-w-0 text-[15.5px] leading-6 font-medium"))
        .child(
            button()
                .app_class(theme_class(neutral_close, radix_close))
                .accessibility_label(|| Some(nsh_core::t!("common.close").into()))
                .disabled(disabled.into_reactive())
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

pub(crate) fn dialog_input() -> nsh_core::element::Input {
    nsh_core::element::input().app_class(theme_class(
        "min-h-9 rounded-md border border-input bg-background px-2 py-1.5 text-[13px] focus:border-ring",
        "min-h-9 rounded-[6px] border border-input bg-background px-2 py-1.5 text-[13px] \
         focus:outline-2 focus:outline-ring focus:outline-offset-[-1px]",
    ))
}

pub(crate) fn focused_dialog_input(close: impl Fn() + 'static) -> nsh_core::element::Input {
    let composing = signal(false);
    dialog_input()
        .auto_focus(true)
        .submit_behavior(SubmitBehavior::Submit)
        .on_composition_change(move |event: &Composition| composing.set(event.composing))
        .on_key_press(move |key: &str| {
            if key == "Escape" && !composing.get_untracked() {
                close();
            }
        })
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

pub(crate) fn dialog_form_actions(cancel: ButtonElement, action: ButtonElement) -> View {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(cancel.flex_none())
        .child(action.flex_1().min_w(px(0.0)))
}

pub(crate) fn focus_dialog_button(button: ButtonElement) -> ButtonElement {
    let target = element_ref();
    let first_layout = Cell::new(true);
    button
        .element_ref(&target)
        .on_layout(move |_: &Bounds<Points>| {
            if first_layout.replace(false) {
                target.focus();
            }
        })
}

pub(crate) fn dialog_secondary() -> ButtonElement {
    button().app_class(theme_class(
        "cursor-pointer disabled:cursor-default h-7 shrink-0 flex-row items-center justify-center rounded-md border border-input bg-background px-3 text-xs text-foreground hover:bg-accent focus-visible:border-ring disabled:opacity-45",
        "cursor-pointer disabled:cursor-default h-7 shrink-0 flex-row items-center justify-center rounded-[4px] border border-input \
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
        "cursor-pointer disabled:cursor-default h-7 shrink-0 flex-row items-center justify-center rounded-md border border-transparent bg-primary px-3 text-xs font-medium text-primary-foreground hover:bg-primary/90 focus-visible:border-ring disabled:opacity-45",
        "cursor-pointer disabled:cursor-default h-7 shrink-0 flex-row items-center justify-center rounded-[4px] border border-transparent \
         bg-primary px-3 text-xs font-medium text-primary-foreground hover:bg-primary-hover \
         active:bg-primary-hover active:opacity-90 \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-2 \
         disabled:bg-muted disabled:text-muted-foreground",
    ))
}

pub(crate) fn dialog_danger() -> ButtonElement {
    button().app_class(theme_class(
        "cursor-pointer disabled:cursor-default h-7 shrink-0 flex-row items-center justify-center rounded-md border border-transparent bg-destructive px-3 text-xs font-medium text-background hover:bg-destructive/90 focus-visible:border-ring disabled:opacity-45",
        "cursor-pointer disabled:cursor-default h-7 shrink-0 flex-row items-center justify-center rounded-[4px] border border-transparent \
         bg-destructive-solid px-3 text-xs font-medium text-destructive-foreground hover:bg-destructive-hover \
         active:bg-destructive-hover active:opacity-90 \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-2 \
         disabled:bg-muted disabled:text-muted-foreground",
    ))
}

pub(crate) fn dialog_body_in_viewport(
    content: impl IntoElement,
    width: f32,
    fraction: f32,
    focus_container: bool,
) -> impl IntoElement {
    dialog_surface(content, width, Some(fraction), focus_container, None, None)
}

pub(crate) fn dialog_body_with_backdrop(
    content: impl IntoElement,
    width: f32,
    focus_container: bool,
    close: impl Fn() + 'static,
) -> impl IntoElement {
    dialog_surface(
        content,
        width,
        Some(0.9),
        focus_container,
        Some(Box::new(close)),
        None,
    )
}

pub(crate) fn command_dialog_body(
    content: impl IntoElement,
    close: impl Fn() + 'static,
) -> impl IntoElement {
    dialog_surface(
        content,
        560.0,
        Some(0.92),
        false,
        Some(Box::new(close)),
        Some(0.12),
    )
}

fn dialog_surface(
    content: impl IntoElement,
    width: f32,
    fraction: Option<f32>,
    focus_container: bool,
    dismiss_backdrop: Option<Box<dyn Fn()>>,
    top_offset: Option<f32>,
) -> impl IntoElement {
    let focus = element_ref();
    let first_layout = Cell::new(true);
    let layer = view().flex_1().items_center();
    let layer = if let Some(offset) = top_offset {
        layer
            .justify_start()
            .pt(move || nsh_core::element::window().height * offset)
            .pb_4()
    } else if fraction.is_some() {
        layer.justify_center().py_4()
    } else {
        layer.justify_center().p_4()
    };
    let uses_glass = crate::appearance::uses_glass();
    let uses_radix = crate::appearance::uses_radix();
    let radius = if fraction.is_some() {
        "rounded-[12px]"
    } else {
        "rounded-(--radius)"
    };
    let surface_class = move || {
        let surface = match (uses_radix(), uses_glass()) {
            (false, false) => "border border-border bg-popover text-popover-foreground shadow-lg",
            (true, false) => {
                "border border-border bg-popover text-popover-foreground \
                 shadow-[0_12px_60px_#0003,0_16px_36px_-20px_#0006] \
                 dark:shadow-[0_12px_60px_#0008,0_16px_36px_-20px_#000b]"
            }
            (false, true) => {
                "border border-workbench-glass-border bg-workbench-glass-popover \
                 text-popover-foreground backdrop-blur-lg \
                 shadow-[0_16px_48px_#0f172a26,0_2px_10px_#0f172a14] \
                 dark:shadow-[0_18px_56px_#0009,0_2px_12px_#0006]"
            }
            (true, true) => {
                "border border-workbench-glass-border bg-workbench-glass-popover \
                 text-popover-foreground backdrop-blur-lg \
                 shadow-[0_16px_54px_#1e3a8a29,0_2px_12px_#1e3a8a14] \
                 dark:shadow-[0_18px_60px_#050918b3,0_2px_12px_#0008]"
            }
        };
        Some(format!("{radius} {surface}").into())
    };
    layer
        .app_class(style_class(
            "bg-foreground/40 dark:bg-background/60",
            "bg-overlay",
            "bg-foreground/20 dark:bg-background/45",
            "bg-foreground/20 dark:bg-background/45",
        ))
        .child(
            dismiss_backdrop
                .map(|close| view().absolute().inset_0().focusable(false).on_press(close)),
        )
        .child(
            view()
                .relative()
                .w(px(width))
                .max_w(relative(fraction.unwrap_or(1.0)))
                .focusable(focus_container)
                .element_ref(&focus)
                .macos_backdrop(move || {
                    uses_glass().then_some(nsh_core::MacOsBackdrop::default())
                })
                .on_layout(move |_: &Bounds<Points>| {
                    if focus_container && first_layout.replace(false) {
                        focus.focus();
                    }
                })
                .app_class(surface_class)
                .child(when(uses_glass, move || {
                    view()
                        .absolute()
                        .inset_0()
                        .overflow_hidden()
                        .pointer_events(nsh_core::PointerEvents::None)
                        .app_class(radius)
                        .child(
                            frost_layer(
                                "inset-0 bg-linear-to-br from-workbench-frost-light via-transparent to-workbench-frost-shade",
                            )
                            .opacity(0.45),
                        )
                        .child(
                            frost_layer(
                                "bg-linear-to-r from-workbench-frost-rim via-workbench-frost-rim to-transparent",
                            )
                            .left(px(0.0))
                            .right(px(0.0))
                            .top(px(0.0))
                            .h(px(1.0)),
                        )
                }))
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
