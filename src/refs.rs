//! Branch and tag badges used by the History graph and commit inspector.
use gitwave_core::domain::history::{CommitRef, CommitRefKind};
use gpui_kit::{
    component::{WindowExt, tooltip::Tooltip},
    prelude::*,
    *,
};
use std::{collections::HashSet, rc::Rc};

pub(crate) type OnContextMenu = Rc<dyn Fn(CommitRef, Point<Pixels>, &mut Window, &mut App)>;

fn short_remote(name: &str) -> &str {
    name.split_once('/').map_or(name, |(_, branch)| branch)
}

fn graph_refs(refs: &[CommitRef]) -> Vec<(&CommitRef, bool)> {
    let locals: HashSet<_> = refs
        .iter()
        .filter(|r| r.kind == CommitRefKind::LocalBranch)
        .map(|r| r.name.as_str())
        .collect();
    let remotes: HashSet<_> = refs
        .iter()
        .filter(|r| r.kind == CommitRefKind::RemoteBranch)
        .map(|r| short_remote(&r.name))
        .collect();
    let mut visible: Vec<_> = refs
        .iter()
        .filter(|r| {
            r.kind != CommitRefKind::RemoteBranch || !locals.contains(short_remote(&r.name))
        })
        .map(|r| {
            (
                r,
                r.kind == CommitRefKind::LocalBranch && remotes.contains(r.name.as_str()),
            )
        })
        .collect();
    visible.sort_by_key(|(r, _)| match r.kind {
        CommitRefKind::Tag => 0,
        CommitRefKind::LocalBranch => 1,
        CommitRefKind::RemoteBranch => 2,
    });
    visible
}

fn short_label(name: &str) -> String {
    let mut utf16 = name.encode_utf16();
    let prefix: Vec<_> = utf16.by_ref().take(20).collect();
    if utf16.next().is_some() {
        format!("{}...", String::from_utf16_lossy(&prefix))
    } else {
        name.to_owned()
    }
}

pub fn badge(r: &CommitRef, synced: bool, truncate: bool, accent: bool) -> Stateful<Div> {
    let icon = match r.kind {
        CommitRefKind::Tag => "tag",
        CommitRefKind::RemoteBranch => "circle",
        CommitRefKind::LocalBranch if synced => "circle-check",
        CommitRefKind::LocalBranch => "git-branch",
    };
    let full_name = r.name.clone();
    let name = if truncate {
        short_label(&full_name)
    } else {
        full_name.clone()
    };
    let color = if accent {
        rgb(crate::palette::accent())
    } else {
        rgb(crate::palette::text_secondary())
    };
    div()
        .id(SharedString::from(format!("{icon}/{}", r.name)))
        .role(Role::Label)
        .aria_label(full_name.clone())
        .aria_value(full_name.clone())
        .tooltip(move |w, cx| Tooltip::new(full_name.clone()).build(w, cx))
        .flex()
        .items_center()
        .min_w_0()
        .max_w_full()
        .gap_1()
        .rounded(px(4.))
        .px(px(6.))
        .py(px(2.))
        .text_size(px(11.))
        .line_height(px(11.))
        .text_color(color)
        .bg(if accent {
            rgba(crate::palette::accent_rgba(0x1a))
        } else {
            rgba(crate::palette::text_muted_rgba(0x0d))
        })
        .when(accent, |d| d.font_weight(FontWeight::MEDIUM))
        .child(
            svg()
                .path(format!("icons/{icon}.svg"))
                .size(px(11.))
                .flex_none()
                .text_color(color),
        )
        .child(div().min_w_0().when(truncate, |d| d.truncate()).child(name))
}

pub(crate) fn context_badge(
    reference: &CommitRef,
    synced: bool,
    truncate: bool,
    accent: bool,
    open: &OnContextMenu,
) -> Stateful<Div> {
    let action = open.clone();
    let selected = reference.clone();
    badge(reference, synced, truncate, accent).on_aux_click(move |event, window, cx| {
        if event.is_secondary() {
            window.prevent_default();
            cx.stop_propagation();
            action(selected.clone(), event.position(), window, cx);
        }
    })
}

pub struct GraphRefs {
    entries: Vec<(CommitRef, bool)>,
    tooltip: SharedString,
}

impl GraphRefs {
    pub fn new(refs: &[CommitRef]) -> Self {
        let sorted = graph_refs(refs);
        let tooltip = sorted
            .iter()
            .map(|(r, _)| r.name.as_str())
            .collect::<Vec<_>>()
            .join("\n")
            .into();
        let entries = sorted
            .into_iter()
            .map(|(r, synced)| (r.clone(), synced))
            .collect();
        Self { entries, tooltip }
    }
}

pub fn column(refs: Option<&Rc<GraphRefs>>, head: bool, open: &OnContextMenu) -> Div {
    let column = div()
        .w(relative(0.2))
        .min_w_0()
        .flex()
        .justify_end()
        .items_center()
        .gap_1()
        .overflow_hidden();
    let Some(refs) = refs else {
        return column;
    };
    let Some((first, synced)) = refs.entries.first() else {
        return column;
    };
    let column = column.child(div().flex_none().flex().child(context_badge(
        first,
        *synced,
        true,
        head && first.kind != CommitRefKind::RemoteBranch,
        open,
    )));
    if refs.entries.len() == 1 {
        return column;
    }
    let title = if crate::commit_header::chinese_ui() {
        format!("全部 refs（{}）", refs.entries.len())
    } else {
        format!("All refs ({})", refs.entries.len())
    };
    let tooltip = refs.tooltip.clone();
    let count = refs.entries.len() - 1;
    let refs = Rc::clone(refs);
    let open = open.clone();
    column.child(
        div()
            .id("more-refs")
            .role(Role::Button)
            .aria_label(title.clone())
            .focusable()
            .tab_stop(true)
            .flex_none()
            .rounded(px(4.))
            .px_1()
            .text_size(px(11.))
            .text_color(rgb(crate::palette::text_secondary()))
            .hover(|d| d.bg(rgb(crate::palette::elevated())))
            .tooltip(move |w, cx| Tooltip::new(tooltip.clone()).build(w, cx))
            .child(format!("+{count}"))
            .on_key_down(|_, _, cx| cx.stop_propagation())
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                let refs = refs.clone();
                let title = title.clone();
                let open = open.clone();
                crate::ui::open_dialog(w, cx, move |d, w, cx| {
                    let parent = open.clone();
                    let from_dialog: OnContextMenu = Rc::new(move |reference, origin, w, cx| {
                        w.close_dialog(cx);
                        parent(reference, origin, w, cx);
                    });
                    let list = div()
                        .id("all-refs")
                        .pt(px(10.))
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap_2()
                        .children(refs.entries.iter().map(|(r, synced)| {
                            context_badge(
                                r,
                                *synced,
                                false,
                                head && r.kind == CommitRefKind::LocalBranch,
                                &from_dialog,
                            )
                        }));
                    crate::ui::dialog_surface(cx, d, w, title.clone(), 0.9, 480., list)
                });
            }),
    )
}

#[cfg(test)]
mod tests {
    use super::{CommitRef, CommitRefKind, graph_refs, short_label};
    use CommitRefKind::*;
    #[test]
    fn refs_merge_only_on_the_same_row_and_preserve_order_within_each_kind() {
        let refs = [
            (RemoteBranch, "upstream/feat/ui"),
            (LocalBranch, "feat/ui"),
            (RemoteBranch, "origin/split"),
            (Tag, "v2"),
            (Tag, "v1"),
            (LocalBranch, "wip"),
            (RemoteBranch, "origin/feat/ui"),
        ]
        .map(|(kind, name)| CommitRef {
            kind,
            name: name.into(),
        });
        let visible: Vec<_> = graph_refs(&refs)
            .into_iter()
            .map(|(r, s)| (r.name.as_str(), s))
            .collect();
        assert_eq!(
            visible,
            [
                ("v2", false),
                ("v1", false),
                ("feat/ui", true),
                ("wip", false),
                ("origin/split", false)
            ]
        );
    }
    #[test]
    fn labels_follow_the_web_utf16_cutoff() {
        assert_eq!(short_label("123456789012345678🙂"), "123456789012345678🙂");
        assert_eq!(
            short_label("123456789012345678🙂x"),
            "123456789012345678🙂..."
        );
    }
}
