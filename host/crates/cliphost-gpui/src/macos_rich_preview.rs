//! Inert, text-only display runs for both Mac previews. The paste payload,
//! URLs, markup, inline images and file references never enter these runs.
use crate::overlay::html::{
    parse_html_preview_with_limits, HtmlBlock, HtmlColor, HtmlInline, HtmlListMarker,
    HtmlPreviewLimits, HtmlTextStyle,
};
use serde::Serialize;

const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const UNDERLINE: u8 = 4;
const STRIKE: u8 = 8;
const MAX_RUNS: usize = 256;

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
struct Run {
    text: String,
    flags: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    colors: Option<[u32; 2]>,
}

#[derive(Debug, Default)]
pub(super) struct RichPreview {
    runs: Vec<Run>,
}

// Preserve hues while keeping pale source text readable on light surfaces
// and dark source text legible on dark ones. Never render invisible ink.
fn colors(color: HtmlColor) -> Option<[u32; 2]> {
    if color.alpha != 255 {
        return None;
    }
    let channels = [color.red, color.green, color.blue].map(u32::from);
    let [r, g, b] = channels;
    let luma = (299 * r + 587 * g + 114 * b) / 1000;
    let pack = |[r, g, b]: [u32; 3]| (r << 16) | (g << 8) | b;
    let light = channels.map(|v| v * 108 / luma.max(108));
    let dark = channels.map(|v| 255 - (255 - v) * 91 / (255 - luma).max(91));
    Some([pack(light), pack(dark)])
}

fn normalized(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl RichPreview {
    fn append(&mut self, text: &str, style: &HtmlTextStyle) -> Option<()> {
        if text.is_empty() {
            return Some(());
        }
        let flags = u8::from(style.font_weight >= 600) * BOLD
            | u8::from(style.italic) * ITALIC
            | u8::from(style.underline) * UNDERLINE
            | u8::from(style.strikethrough) * STRIKE;
        let colors = style.color.and_then(colors);
        if let Some(run) = self.runs.last_mut() {
            if run.flags == flags && run.colors == colors {
                run.text.push_str(text);
                return Some(());
            }
        }
        if self.runs.len() >= MAX_RUNS {
            return None;
        }
        self.runs.push(Run {
            text: text.to_owned(),
            flags,
            colors,
        });
        Some(())
    }

    /// Compare the projection with the *entire* authorized plain body.
    /// A mismatched HTML alternative must not reveal a different message.
    pub(super) fn project(html: &str, body: &str, limit: usize) -> Option<Self> {
        if html.len() > 64 * 1024
            || html.contains('\0')
            || body.trim().is_empty()
            || body.chars().nth(limit).is_some()
            || crate::sensitive_text::contains_sensitive_text(body)
            || (cliphost_core::cf_html::looks_like_complete_format(html)
                && cliphost_core::cf_html::fragment_range(html).is_none())
        {
            return None;
        }
        let preview = parse_html_preview_with_limits(
            html,
            &HtmlPreviewLimits {
                max_input_bytes: 64 * 1024,
                max_nodes: 2048,
                max_depth: 48,
                max_text_chars: limit,
                max_blocks: 128,
                // Stop before even classifying an image source.
                max_images: 0,
            },
        );
        if preview.truncated {
            return None;
        }
        let mut out = Self::default();
        let mut unmarked = String::new();
        let default = HtmlTextStyle::default();
        for (index, block) in preview.blocks.iter().enumerate() {
            let para = match block {
                HtmlBlock::Paragraph(p) | HtmlBlock::Preformatted(p) => p,
                HtmlBlock::Table(_) | HtmlBlock::Rule => return None,
            };
            if index > 0 {
                out.append("\n", &default)?;
                unmarked.push('\n');
            }
            if let Some(marker) = &para.marker {
                out.append(&"  ".repeat(para.indent.min(6)), &default)?;
                match marker {
                    HtmlListMarker::Ordered(n) => out.append(&format!("{n}. "), &default)?,
                    HtmlListMarker::Unordered => out.append("• ", &default)?,
                }
            }
            for inline in &para.inlines {
                let (text, style) = match inline {
                    HtmlInline::Text(run) => (run.text.as_str(), &run.style),
                    HtmlInline::LineBreak => ("\n", &default),
                    HtmlInline::Image(_) => return None,
                };
                out.append(text, style)?;
                unmarked.push_str(text);
            }
        }
        let shown = out.runs.iter().map(|run| run.text.as_str()).collect::<String>();
        let expected = normalized(body);
        if shown.chars().nth(limit).is_some()
            || shown.chars().any(|ch| ch.is_control() && !matches!(ch, '\t' | '\r' | '\n'))
            || (normalized(&unmarked) != expected && normalized(&shown) != expected)
            || crate::sensitive_text::contains_sensitive_text(&shown)
        {
            return None;
        }
        Some(out)
    }

    #[cfg(any(all(target_os = "macos", feature = "fusion"), test))]
    pub(crate) fn encode(&self) -> Option<Vec<u8>> {
        let data = serde_json::to_vec(&self.runs).ok()?;
        (data.len() <= 64 * 1024).then_some(data)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn styled(&self, dark: bool) -> gpui::StyledText {
        use gpui::{px, rgb, FontStyle, FontWeight, HighlightStyle, StrikethroughStyle, UnderlineStyle};
        let mut text = String::new();
        let mut highlights = Vec::with_capacity(self.runs.len());
        for run in &self.runs {
            let start = text.len();
            text.push_str(&run.text);
            highlights.push((
                start..text.len(),
                HighlightStyle {
                    font_weight: (run.flags & BOLD != 0).then_some(FontWeight::BOLD),
                    font_style: (run.flags & ITALIC != 0).then_some(FontStyle::Italic),
                    underline: (run.flags & UNDERLINE != 0).then_some(UnderlineStyle {
                        thickness: px(1.),
                        ..Default::default()
                    }),
                    strikethrough: (run.flags & STRIKE != 0).then_some(StrikethroughStyle {
                        thickness: px(1.),
                        ..Default::default()
                    }),
                    color: run.colors.map(|c| rgb(c[usize::from(dark)]).into()),
                    ..Default::default()
                },
            ));
        }
        gpui::StyledText::new(text).with_highlights(highlights)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_hover_rich_styles_lists_and_breaks_are_bounded_text_runs() {
        let html = "<ol><li><b>甲🦀</b><br><i>二</i></li><li><span style='color:#a00000'><u>Blue</u></span></li></ol>";
        for body in ["甲🦀\r\n二\nBlue", "1. 甲🦀\n二\n2. Blue"] {
            let preview = RichPreview::project(html, body, 2048).unwrap();
            let text = preview.runs.iter().map(|r| r.text.as_str()).collect::<String>();
            assert_eq!(text, "1. 甲🦀\n二\n2. Blue");
            assert!(preview.runs.iter().any(|r| r.flags == BOLD && r.text == "甲🦀"));
            assert!(preview.runs.iter().any(|r| r.flags == ITALIC && r.text == "二"));
            let color = preview.runs.iter().find(|r| r.text == "Blue").unwrap();
            assert_eq!(color.flags, UNDERLINE);
            let [light, dark] = color.colors.unwrap();
            assert_eq!(light, 0xa00000);
            assert_ne!(light, dark);
        }
        let bullets = RichPreview::project("<ul><li><s>Old</s></li></ul>", "Old", 2048).unwrap();
        assert_eq!(bullets.runs[0].text, "• ");
        assert_eq!(bullets.runs.last().unwrap().flags, STRIKE);
    }

    #[test]
    fn macos_quick_rich_preview_never_exports_markup_links_hidden_text_or_images() {
        let input = "<p onclick='go()'><a href='file:///secret'>Safe</a><script>secret</script><span hidden>secret</span></p>";
        let preview = RichPreview::project(input, "Safe", 4096).unwrap();
        let wire = String::from_utf8(preview.encode().unwrap()).unwrap();
        assert!(wire.contains("Safe"));
        for forbidden in ["secret", "file:", "script", "href", "onclick", "go()", "<"] {
            assert!(!wire.contains(forbidden));
        }
        for src in ["https://example.invalid/x", "file:///private/image", "data:image/png;base64,AAAA"] {
            let html = format!("<b>ok</b><img src='{src}'>");
            assert!(RichPreview::project(&html, "ok", 4096).is_none());
        }
    }

    #[test]
    fn macos_hover_rich_preview_rejects_mismatch_secrets_and_limits() {
        for (html, body) in [
            ("<b>other</b>", "visible"),
            ("<b>password=abc123</b>", "password=abc123"),
            ("<b>hello</b>", ""),
            ("<b>hello\0</b>", "hello"),
            ("<table><tr><td>cell</td></tr></table>", "cell"),
        ] {
            assert!(RichPreview::project(html, body, 2048).is_none());
        }
        let long = "甲".repeat(2049);
        assert!(RichPreview::project(&long, &long, 2048).is_none());
        assert!(RichPreview::project(&format!("<!--{}-->ok", "x".repeat(65536)), "ok", 4096).is_none());
        assert!(RichPreview::project(&"<b>甲</b>乙".repeat(129), &"甲乙".repeat(129), 4096).is_none());
    }
}
