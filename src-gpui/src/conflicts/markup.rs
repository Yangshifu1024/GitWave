use crate::locale;
use gpui_kit::{FontWeight, HighlightStyle, component::input::TextDecoration, rgb};
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Hunk {
    pub line: usize,
    pub selection: Range<usize>,
}

pub(super) fn parse(value: &str) -> (Vec<Hunk>, Vec<TextDecoration>) {
    let mut start = None;
    let mut hunks = Vec::new();
    let mut decorations = Vec::new();
    let mut offset = 0;
    for (row, raw) in value.split_inclusive('\n').enumerate() {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        let visible = line.strip_suffix('\r').unwrap_or(line);
        let span = offset..offset + visible.len();
        let ours = is_marker(line, "<<<<<<<");
        let theirs = is_marker(line, ">>>>>>>");
        let style = if ours || theirs {
            Some(marker_style(0xff383c))
        } else if is_marker(line, "|||||||") || matches!(line, "=======" | "=======\r") {
            Some(marker_style(crate::palette::text_secondary()))
        } else {
            start.map(|_| HighlightStyle {
                background_color: Some(rgb(0xffe7e8).into()),
                ..Default::default()
            })
        };
        if let Some(style) = style
            && !span.is_empty()
        {
            decorations.push(TextDecoration::new(span.clone(), style));
        }
        if ours && start.is_none() {
            start = Some((row, offset));
        } else if theirs && let Some((line, from)) = start.take() {
            hunks.push(Hunk {
                line,
                selection: from..span.end,
            });
        }
        offset += raw.len();
    }
    if let Some((line, from)) = start {
        hunks.push(Hunk {
            line,
            selection: from..from,
        });
    }
    (hunks, decorations)
}

fn is_marker(line: &str, prefix: &str) -> bool {
    line.strip_prefix(prefix)
        .is_some_and(|tail| tail.chars().next().is_none_or(locale::web_whitespace))
}

fn marker_style(color: u32) -> HighlightStyle {
    HighlightStyle {
        color: Some(rgb(color).into()),
        background_color: Some(rgb(0xffd3d4).into()),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_byte_offsets_for_diff3_crlf_and_unterminated_text() {
        let value = "<<<<<<<< ignored\r\n<<<<<<< ours\r\n内容\r\n||||||| base\r\n=======\r\n>>>>>>> theirs\r\n<<<<<<<\r\n👋";
        let (hunks, decorations) = parse(value);
        assert_eq!(hunks.len(), 2);
        assert_eq!(hunks[0].line, 1);
        assert_eq!(
            &value[hunks[0].selection.clone()],
            "<<<<<<< ours\r\n内容\r\n||||||| base\r\n=======\r\n>>>>>>> theirs"
        );
        assert_eq!(hunks[1].line, 6);
        assert!(hunks[1].selection.is_empty());
        assert_eq!(decorations.len(), 7);
        assert_eq!(&value[decorations[1].range.clone()], "内容");
        assert_eq!(
            decorations[1].style.background_color,
            Some(rgb(0xffe7e8).into())
        );
        assert_eq!(
            decorations[3].style.color,
            Some(rgb(crate::palette::text_secondary()).into())
        );
        assert_eq!(&value[decorations[6].range.clone()], "👋");
    }
}
