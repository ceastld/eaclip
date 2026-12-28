//! Native Markdown for read-only UI surfaces. Raw HTML is skipped and images
//! contribute their alt text. The caller owns opening HTTPS links.

use std::{ops::Range, rc::Rc};

use gpui::{
    div, prelude::*, px, relative, AnyElement, App, Div, ElementId, FocusHandle, FontStyle,
    FontWeight, HighlightStyle, Hsla, InteractiveText, KeyDownEvent, SharedString,
    StrikethroughStyle, StyledText, UnderlineStyle, Window,
};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

pub(crate) struct MarkdownPalette {
    pub text: Hsla,
    pub heading: Hsla,
    pub link: Hsla,
    pub border: Hsla,
    pub code_background: Hsla,
    pub focus_background: Hsla,
}

#[derive(Default)]
pub(crate) struct MarkdownView {
    source: String,
    document: Document,
    link_focus: Vec<FocusHandle>,
    revision: usize,
}

impl MarkdownView {
    pub(crate) fn set_source(&mut self, source: &str, cx: &App) {
        if self.source != source {
            self.source = source.to_owned();
            self.document = Document::parse(source);
            self.link_focus = (0..self.document.link_count)
                .map(|_| cx.focus_handle())
                .collect();
            self.revision += 1;
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.document.blocks.is_empty()
    }

    pub(crate) fn focus_handles(&self) -> &[FocusHandle] {
        &self.link_focus
    }

    pub(crate) fn render(
        &self,
        id: impl Into<ElementId>,
        palette: MarkdownPalette,
        window: &Window,
        open: Option<impl Fn(&str, &mut App) + 'static>,
    ) -> impl IntoElement {
        let render = MarkdownRender {
            palette,
            window,
            open: open.map(|open| Rc::new(open) as OpenLink),
            view: self,
        };
        div().id(id).w_full().min_w_0().child(
            render
                .blocks(&self.document.blocks)
                .id(("markdown-content", self.revision))
                .text_size(px(12.5))
                .line_height(relative(1.6))
                .text_color(render.palette.text),
        )
    }
}

type OpenLink = Rc<dyn Fn(&str, &mut App)>;

struct MarkdownRender<'a> {
    palette: MarkdownPalette,
    window: &'a Window,
    open: Option<OpenLink>,
    view: &'a MarkdownView,
}

impl MarkdownRender<'_> {
    fn blocks(&self, blocks: &[Block]) -> Div {
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(blocks.iter().enumerate().map(|(index, block)| {
                let content = self.block(block);
                if index > 0 && matches!(block, Block::Heading(..)) {
                    div().pt(px(8.0)).child(content).into_any_element()
                } else {
                    content
                }
            }))
    }

    fn block(&self, block: &Block) -> AnyElement {
        match block {
            Block::Paragraph(inline) => self.inline(inline).into_any_element(),
            Block::Heading(level, inline) => self
                .inline(inline)
                .text_size(px(match level {
                    HeadingLevel::H1 => 16.0,
                    HeadingLevel::H2 => 14.0,
                    _ => 13.0,
                }))
                .line_height(relative(1.35))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(self.palette.heading)
                .into_any_element(),
            Block::Quote(blocks) => self
                .blocks(blocks)
                .border_l_2()
                .border_color(self.palette.border)
                .pl(px(10.0))
                .into_any_element(),
            Block::List(start, items) => div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .children(items.iter().enumerate().map(|(index, item)| {
                    let marker = start.map_or_else(
                        || "•".to_owned(),
                        |start| format!("{}.", start.saturating_add(index as u64)),
                    );
                    div()
                        .min_w_0()
                        .flex()
                        .items_start()
                        .gap(px(6.0))
                        .child(div().flex_none().min_w(px(10.0)).text_color(self.palette.link).child(marker))
                        // A zero flex basis can wrap the item at zero width during
                        // intrinsic layout, before the settings column has a width.
                        .child(div().flex_auto().min_w_0().child(self.block(item)))
                }))
                .into_any_element(),
            Block::Item(blocks) => self.blocks(blocks).into_any_element(),
            Block::Code(text) => div()
                .min_w_0()
                .p(px(8.0))
                .rounded(px(6.0))
                .bg(self.palette.code_background)
                .font_family("Consolas")
                .child(text.clone())
                .into_any_element(),
            Block::Rule => div().h(px(1.0)).bg(self.palette.border).into_any_element(),
        }
    }

    fn inline(&self, inline: &Inline) -> Div {
        let row = div().relative().w_full().min_w_0();
        let text =
            StyledText::new(inline.text.clone()).with_highlights(inline.spans.iter().map(|span| {
                let link = span.link.filter(|_| self.open.is_some());
                let focused =
                    link.is_some_and(|index| self.view.link_focus[index].is_focused(self.window));
                (
                    span.range.clone(),
                    HighlightStyle {
                        color: link.map(|_| self.palette.link),
                        font_weight: span.style.strong.then_some(FontWeight::BOLD),
                        font_style: span.style.emphasis.then_some(FontStyle::Italic),
                        background_color: if focused {
                            Some(self.palette.focus_background)
                        } else {
                            span.style.code.then_some(self.palette.code_background)
                        },
                        underline: link.map(|_| UnderlineStyle {
                            thickness: px(1.0),
                            ..Default::default()
                        }),
                        strikethrough: span.style.strike.then_some(StrikethroughStyle {
                            thickness: px(1.0),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                )
            }));
        let Some((open, first)) = self.open.as_ref().zip(inline.links.first()) else {
            return row.child(text);
        };
        let click = open.clone();
        let targets: Vec<_> = inline.links.iter().map(|link| link.url.clone()).collect();
        row.child(
            InteractiveText::new(("markdown-inline", first.index), text).on_click(
                inline.links.iter().map(|link| link.range.clone()).collect(),
                move |index, _, cx| click(&targets[index], cx),
            ),
        )
        // The focus anchors leave text shaping and wrapping to one StyledText.
        .children(inline.links.iter().map(|link| {
            let open = open.clone();
            let url = link.url.clone();
            div()
                .id(("markdown-link", link.index))
                .absolute()
                .size_0()
                .track_focus(&self.view.link_focus[link.index])
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        window.prevent_default();
                        cx.stop_propagation();
                        open(&url, cx);
                    }
                })
        }))
    }
}

#[derive(Default)]
struct Document {
    blocks: Vec<Block>,
    link_count: usize,
}

enum Block {
    Paragraph(Inline),
    Heading(HeadingLevel, Inline),
    Quote(Vec<Block>),
    List(Option<u64>, Vec<Block>),
    Item(Vec<Block>),
    Code(String),
    Rule,
}

#[derive(Default)]
struct Inline {
    text: String,
    spans: Vec<Span>,
    links: Vec<Link>,
}

struct Link {
    index: usize,
    range: Range<usize>,
    url: SharedString,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct InlineStyle {
    strong: bool,
    emphasis: bool,
    strike: bool,
    code: bool,
}

struct Span {
    range: Range<usize>,
    style: InlineStyle,
    link: Option<usize>,
}

#[derive(Default)]
struct InlineBuilder {
    content: Inline,
    styles: Vec<InlineStyle>,
    link: Option<(usize, String)>,
    image_depth: usize,
}

impl InlineBuilder {
    fn push_text(&mut self, text: &str, code: bool, link_index: usize) {
        let start = self.content.text.len();
        self.content.text.push_str(text);
        let end = self.content.text.len();
        let mut style = self.styles.last().copied().unwrap_or_default();
        style.code = code;
        let link = self.link.as_ref().map(|_| link_index);
        if start != end && (style != InlineStyle::default() || link.is_some()) {
            self.content.spans.push(Span {
                range: start..end,
                style,
                link,
            });
        }
    }

    fn push(&mut self, event: Event<'_>, link_count: &mut usize) {
        match event {
            Event::Text(text) => self.push_text(&text, false, *link_count),
            Event::Code(text) => self.push_text(&text, true, *link_count),
            Event::SoftBreak => self.push_text(" ", false, *link_count),
            Event::HardBreak => self.push_text("\n", false, *link_count),
            Event::TaskListMarker(checked) => {
                self.push_text(if checked { "☑ " } else { "☐ " }, false, *link_count);
            }
            Event::Start(tag @ (Tag::Strong | Tag::Emphasis | Tag::Strikethrough)) => {
                let mut style = self.styles.last().copied().unwrap_or_default();
                style.strong |= tag == Tag::Strong;
                style.emphasis |= tag == Tag::Emphasis;
                style.strike |= tag == Tag::Strikethrough;
                self.styles.push(style);
            }
            Event::End(TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough) => {
                self.styles.pop();
            }
            Event::Start(Tag::Image { .. }) => self.image_depth += 1,
            Event::End(TagEnd::Image) => self.image_depth -= 1,
            Event::Start(Tag::Link { dest_url, .. }) if self.image_depth == 0 => {
                self.link = https_link(&dest_url).map(|url| (self.content.text.len(), url));
            }
            Event::End(TagEnd::Link) if self.image_depth == 0 => {
                if let Some((start, url)) = self.link.take() {
                    let end = self.content.text.len();
                    if start != end {
                        self.content.links.push(Link {
                            index: *link_count,
                            range: start..end,
                            url: url.into(),
                        });
                        *link_count += 1;
                    }
                }
            }
            _ => {}
        }
    }

    fn flush_paragraph(&mut self, blocks: &mut Vec<Block>) {
        if !self.content.text.is_empty() {
            blocks.push(Block::Paragraph(std::mem::take(&mut self.content)));
        }
    }
}

pub(crate) fn https_link(source: &str) -> Option<String> {
    let url = url::Url::parse(source).ok()?;
    (url.scheme() == "https" && url.has_host()).then(|| url.into())
}

impl Document {
    fn parse(source: &str) -> Self {
        let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
        let mut link_count = 0;
        let blocks = parse_blocks(&mut Parser::new_ext(source, options), &mut link_count, 0);
        Self { blocks, link_count }
    }
}

fn parse_blocks<'a>(
    events: &mut impl Iterator<Item = Event<'a>>,
    link_count: &mut usize,
    depth: usize,
) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut inline = InlineBuilder::default();
    while let Some(event) = events.next() {
        match event {
            Event::End(TagEnd::Item | TagEnd::List(_) | TagEnd::BlockQuote(_)) if depth > 0 => {
                break
            }
            Event::Start(Tag::Heading { .. } | Tag::HtmlBlock) | Event::End(TagEnd::Paragraph) => {
                inline.flush_paragraph(&mut blocks);
            }
            Event::End(TagEnd::Heading(level)) => {
                blocks.push(Block::Heading(level, std::mem::take(&mut inline.content)));
            }
            Event::Start(tag @ (Tag::Item | Tag::List(_) | Tag::BlockQuote(_))) => {
                inline.flush_paragraph(&mut blocks);
                // Bound the depth of the GPUI element tree for remote documents.
                if depth == 24 {
                    skip_container(events);
                    continue;
                }
                let children = parse_blocks(events, link_count, depth + 1);
                blocks.push(match tag {
                    Tag::Item => Block::Item(children),
                    Tag::List(start) => Block::List(start, children),
                    _ => Block::Quote(children),
                });
            }
            Event::Start(Tag::CodeBlock(_)) => {
                inline.flush_paragraph(&mut blocks);
                let mut code = String::new();
                for event in events.by_ref() {
                    match event {
                        Event::Text(text) => code.push_str(&text),
                        Event::End(TagEnd::CodeBlock) => break,
                        _ => {}
                    }
                }
                code.truncate(code.strip_suffix('\n').map_or(code.len(), str::len));
                blocks.push(Block::Code(code));
            }
            Event::Rule => {
                inline.flush_paragraph(&mut blocks);
                blocks.push(Block::Rule);
            }
            event => inline.push(event, link_count),
        }
    }
    inline.flush_paragraph(&mut blocks);
    blocks
}

fn skip_container<'a>(events: &mut impl Iterator<Item = Event<'a>>) {
    let mut depth = 1;
    for event in events {
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_notes_render_as_heading_list_and_inline_download_link() {
        let url = "https://github.com/ceastld/eaclip/releases/download/rust-v0.32.11/eaclip-0.32.11-windows-x64.zip";
        let source = format!(
            "# ClipHost 0.32.11 收藏列表排版\r\n\r\n- 收藏页沿用剪贴板的排版。\r\n\r\n本版提供 Windows x64。[下载便携包]({url})"
        );
        let document = Document::parse(&source);
        let [Block::Heading(HeadingLevel::H1, heading), Block::List(None, items), Block::Paragraph(body)] =
            document.blocks.as_slice()
        else {
            panic!("expected a heading, list and paragraph");
        };
        assert_eq!(heading.text, "ClipHost 0.32.11 收藏列表排版");
        assert!(
            matches!(items.as_slice(), [Block::Item(blocks)] if matches!(
                blocks.as_slice(), [Block::Paragraph(item)] if item.text == "收藏页沿用剪贴板的排版。"
            ))
        );
        assert_eq!(body.text, "本版提供 Windows x64。下载便携包");
        let [link] = body.links.as_slice() else {
            panic!("expected one download link");
        };
        assert_eq!(&body.text[link.range.clone()], "下载便携包");
        assert_eq!(link.url.as_ref(), url);
    }

    #[test]
    fn inline_ranges_follow_visible_unicode_and_only_https_links_are_interactive() {
        let document = Document::parse(
            "[**粗体**和`代码`][safe] [另一个](https://example.com/next) \
             [本地](file:///tmp/file) ![[图片](https://example.com/alt)](https://example.com/image.png) <br>尾部\n\n\
             [safe]: https://example.com/a_(b) \"标题\"",
        );
        let [Block::Paragraph(body)] = document.blocks.as_slice() else {
            panic!("expected one paragraph");
        };
        assert_eq!(body.text, "粗体和代码 另一个 本地 图片 尾部");
        assert_eq!(document.link_count, 2);
        assert_eq!(body.links[0].url.as_ref(), "https://example.com/a_(b)");
        assert_eq!(&body.text[body.links[0].range.clone()], "粗体和代码");
        assert_eq!(&body.text[body.links[1].range.clone()], "另一个");
        assert!(body
            .spans
            .iter()
            .any(|span| span.style.strong && span.link == Some(0)));
        assert!(body
            .spans
            .iter()
            .any(|span| span.style.code && span.link == Some(0)));
    }

    #[test]
    fn tight_list_text_stays_separate_from_nested_blocks() {
        let document =
            Document::parse("3. Intro\n   ## Heading\n   > ```text\n   >   code\n   > ```");
        let [Block::List(Some(3), items)] = document.blocks.as_slice() else {
            panic!("expected one ordered list starting at 3");
        };
        let [Block::Item(blocks)] = items.as_slice() else {
            panic!("expected one list item");
        };
        let [Block::Paragraph(intro), Block::Heading(HeadingLevel::H2, heading), Block::Quote(quote)] =
            blocks.as_slice()
        else {
            panic!("expected the item to contain three distinct blocks");
        };
        assert_eq!(intro.text, "Intro");
        assert_eq!(heading.text, "Heading");
        assert!(matches!(quote.as_slice(), [Block::Code(code)] if code == "  code"));
    }
}
