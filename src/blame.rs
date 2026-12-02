//! Line annotation for the file currently selected in History or Changes.
use crate::history::Repository;
use gitwave_core::application::use_cases::selected_repo_path;
use gitwave_core::domain::blame::BlameLine;
use gitwave_core::infrastructure::git::blame::blame_file;
use gpui_kit::{prelude::*, *};
use std::ops::Range;

pub struct Session {
    pub path: String,
    pub lines: Option<Result<Vec<BlameLine>, String>>,
    pub scroll: UniformListScrollHandle,
}

pub fn load(target: &Repository, path: &str) -> Result<Vec<BlameLine>, String> {
    let root = selected_repo_path(&target.core, &target.workspace, &target.repo)
        .map_err(|error| error.to_string())?;
    let repo = target
        .core
        .open_repo(&root)
        .map_err(|error| error.to_string())?;
    blame_file(&repo, path).map_err(|error| error.to_string())
}

pub fn short_sha(sha: &str) -> &str {
    let end = sha
        .char_indices()
        .nth(7)
        .map(|(index, _)| index)
        .unwrap_or(sha.len());
    &sha[..end]
}

pub fn view<B>(session: &Session, on_back: B, cx: &App) -> AnyElement
where
    B: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    let header = div()
        .h(px(40.))
        .flex_none()
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .border_b_1()
        .border_color(rgb(crate::palette::border()))
        .bg(rgb(crate::palette::elevated()))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .child(session.path.clone()),
        )
        .child(back_button(on_back));
    let body = match &session.lines {
        None => div()
            .p_3()
            .text_color(rgb(crate::palette::text_muted()))
            .child(crate::locale::repo_blame("loading"))
            .into_any_element(),
        Some(Err(error)) => div()
            .p_3()
            .text_color(rgb(0xff383c))
            .child(error.clone())
            .into_any_element(),
        Some(Ok(lines)) if lines.is_empty() => div()
            .p_3()
            .text_color(rgb(crate::palette::text_muted()))
            .child(crate::locale::repo_blame("empty"))
            .into_any_element(),
        Some(Ok(lines)) => {
            let lines = lines.clone();
            let list = uniform_list(
                "blame-lines",
                lines.len(),
                move |range: Range<usize>, _, _| {
                    range
                        .filter_map(|index| lines.get(index).map(row))
                        .collect()
                },
            )
            .size_full()
            .track_scroll(&session.scroll);
            div()
                .size_full()
                .relative()
                .child(list)
                .child(crate::ui::vertical_scrollbar(
                    cx,
                    "blame-scrollbar",
                    &session.scroll,
                ))
                .into_any_element()
        }
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(header)
        .child(div().flex_1().min_h_0().child(body))
        .into_any_element()
}

fn back_button<B>(on_back: B) -> impl IntoElement + use<B>
where
    B: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    div()
        .id("blame-back")
        .focusable()
        .tab_stop(true)
        .focus_visible(|d| d.border_1().border_color(rgb(crate::palette::accent())))
        .role(Role::Button)
        .aria_label(crate::locale::diff_preview("back"))
        .px_2()
        .text_size(px(12.))
        .text_color(rgb(crate::palette::text_secondary()))
        .child(crate::locale::diff_preview("back"))
        .on_click(on_back)
}

fn row(line: &BlameLine) -> Div {
    div()
        .h(px(crate::fonts::mono_px(20.)))
        .w_full()
        .flex()
        .items_center()
        .font(crate::fonts::mono())
        .text_size(px(crate::fonts::mono_px(12.)))
        .line_height(px(crate::fonts::mono_px(20.)))
        .child(
            div()
                .w(px(crate::fonts::mono_px(72.)))
                .flex_none()
                .px_2()
                .text_color(rgb(crate::palette::accent()))
                .child(short_sha(&line.sha).to_string()),
        )
        .child(
            div()
                .w(px(crate::fonts::mono_px(140.)))
                .flex_none()
                .truncate()
                .text_color(rgb(crate::palette::text_secondary()))
                .child(line.author.clone()),
        )
        .child(
            div()
                .w(px(crate::fonts::mono_px(40.)))
                .flex_none()
                .pr_2()
                .text_right()
                .text_color(rgb(crate::palette::text_muted()))
                .child(line.line_no.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px_2()
                .whitespace_nowrap()
                .text_color(rgb(crate::palette::text_primary()))
                .child(line.content.clone()),
        )
}

pub fn button<B>(on_blame: B) -> impl IntoElement + use<B>
where
    B: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    div()
        .id("diff-blame")
        .focusable()
        .tab_stop(true)
        .focus_visible(|d| d.border_1().border_color(rgb(crate::palette::accent())))
        .role(Role::Button)
        .aria_label(crate::locale::diff_file("blame"))
        .px_2()
        .text_size(px(12.))
        .text_color(rgb(crate::palette::text_secondary()))
        .child(crate::locale::diff_file("blame"))
        .on_click(on_blame)
}

#[cfg(test)]
mod tests {
    use super::short_sha;

    #[test]
    fn short_sha_stops_after_seven_characters() {
        assert_eq!(short_sha("eaeb70e3c5248fdd"), "eaeb70e");
        assert_eq!(short_sha("abc"), "abc");
        assert_eq!(short_sha("中文提交号多余啊"), "中文提交号多余");
    }
}
