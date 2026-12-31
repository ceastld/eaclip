//! Page offsets refer to the original UTF-8 record. Keep the full body on
//! the preview worker and only shape a bounded page on the GPUI thread.
use super::HOVER_TEXT_LIMIT;
use cliphost_core::macos_link::{hover_addresses, MacInlineAddress};
use std::{ops::Range, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone)]
pub(super) struct Pages {
    starts: Arc<[usize]>,
    pub count: usize,
}

pub(super) struct Page {
    pub index: usize,
    pub hidden: bool,
    pub links: Vec<MacInlineAddress>,
}

impl Pages {
    // A pin contains the full body, even if the user is reading page one.
    pub fn can_pin(body: &str, masked: bool) -> bool {
        !masked
            || (body.len() <= 16 * 1024 && !crate::sensitive_text::contains_sensitive_text(body))
    }

    pub fn new(body: &str) -> Option<Self> {
        if body.is_empty() || body.len() > 1024 * 1024 {
            return None;
        }
        let mut starts = vec![0];
        let mut count = 0;
        let mut from = 0;
        let mut gap = None;
        for (offset, cluster) in body.grapheme_indices(true) {
            let chars = cluster.chars().count();
            // Do not split CRLF, combining marks or joined emoji. A single
            // oversized cluster must not create an unbounded layout.
            if chars > HOVER_TEXT_LIMIT {
                return None;
            }
            if count - from + chars > HOVER_TEXT_LIMIT {
                let (at, n) = gap
                    .take()
                    .filter(|&(_, n)| count - n + chars <= HOVER_TEXT_LIMIT)
                    .unwrap_or((offset, count));
                starts.push(at);
                from = n;
            }
            count += chars;
            if count - from >= HOVER_TEXT_LIMIT * 3 / 4 && cluster.chars().all(char::is_whitespace)
            {
                gap = Some((offset + cluster.len(), count));
            }
        }
        starts.push(body.len());
        Some(Self {
            starts: starts.into(),
            count,
        })
    }

    pub fn len(&self) -> usize {
        self.starts.len() - 1
    }

    pub fn page(
        &self,
        body: &str,
        index: usize,
        rich: bool,
        masked: bool,
    ) -> Option<(String, Page)> {
        let range = *self.starts.get(index)?..*self.starts.get(index.checked_add(1)?)?;
        let slice = body.get(range.clone())?;
        let hidden = masked && !visible_under_mask(body, range.clone(), rich);
        let links = if rich
            || masked
            || (self.len() == 1 && cliphost_core::macos_link::validated_url(slice).is_some())
        {
            Vec::new()
        } else {
            hover_addresses(body, range, crate::sensitive_text::contains_sensitive_text)
        };
        let text = if hidden {
            String::new()
        } else {
            slice.to_owned()
        };
        Some((
            text,
            Page {
                index,
                hidden,
                links,
            },
        ))
    }
}

// Check the complete lines touching this page, including the prefix before
// the page and any suffix beyond it. Never slice UTF-8 at a byte budget.
fn visible_under_mask(body: &str, page: Range<usize>, rich: bool) -> bool {
    const BUDGET: usize = 16 * 1024;
    if page == (0..body.len()) {
        return !rich || !crate::sensitive_text::contains_sensitive_text(body);
    }
    let bytes = body.as_bytes();
    let from = page.start.saturating_sub(BUDGET);
    let start = match bytes[from..page.start].iter().rposition(|&b| b == b'\n') {
        Some(i) => from + i + 1,
        None if from == 0 => 0,
        None => return false,
    };
    let limit = (start + BUDGET).min(bytes.len());
    if page.end > limit {
        return false;
    }
    let end = if bytes[page.end - 1] == b'\n' {
        page.end
    } else if let Some(i) = bytes[page.end..limit].iter().position(|&b| b == b'\n') {
        page.end + i
    } else if limit == bytes.len() {
        limit
    } else {
        return false;
    };
    !crate::sensitive_text::contains_sensitive_text(&body[start..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_hover_pages_preserve_graphemes_line_breaks_and_exact_text() {
        for text in [
            format!(
                "{}👩🏽‍💻a\u{301}\r\n{}",
                "甲".repeat(2047),
                "🙂汉字 ".repeat(5000)
            ),
            format!("{}\r\n{}", "1".repeat(2047), "字".repeat(2049)),
            "x".repeat(1024 * 1024),
        ] {
            let plan = Pages::new(&text).unwrap();
            assert_eq!(plan.count, text.chars().count());
            let mut all = String::new();
            for index in 0..plan.len() {
                let (current, page) = plan.page(&text, index, false, false).unwrap();
                assert!(!current.is_empty() && current.chars().count() <= HOVER_TEXT_LIMIT);
                assert!(!current.ends_with(['\r', '\u{200d}', '👩', '🏽', 'a']));
                assert_eq!(page.index, index);
                assert!(!page.hidden);
                all.push_str(&current);
            }
            assert_eq!(all, text);
            assert!(plan.page(&text, usize::MAX, false, false).is_none());
            assert!(plan.page(&text, plan.len(), false, false).is_none());
        }
        assert!(Pages::new(&"x".repeat(1024 * 1024 + 1)).is_none());
        assert!(Pages::new(&format!("a{}", "\u{301}".repeat(HOVER_TEXT_LIMIT))).is_none());
    }

    #[test]
    fn macos_hover_pages_mask_complete_boundary_lines_and_bound_multibyte_work() {
        let tail = format!("{}\npassword=hidden", "文".repeat(3000));
        let plan = Pages::new(&tail).unwrap();
        assert!(!plan.page(&tail, 0, false, true).unwrap().1.hidden);
        assert!(!Pages::can_pin(&tail, true));
        assert!(Pages::can_pin(&tail, false));
        assert!(Pages::can_pin("普通文本", true));
        assert!(!Pages::can_pin(&"🦀".repeat(5000), true));
        for text in [
            format!("{}\npassword=abc{}", "a".repeat(1500), "z".repeat(2800)),
            "🦀".repeat(9000),
        ] {
            let pages = Pages::new(&text).unwrap();
            for i in 0..pages.len() {
                let (sample, state) = pages.page(&text, i, false, true).unwrap();
                assert!(sample.is_empty() && state.hidden && state.links.is_empty());
            }
        }
        let text = "安全文字 🧭\r\n".repeat(6000);
        let pages = Pages::new(&text).unwrap();
        for i in 0..pages.len() {
            let (shown, state) = pages.page(&text, i, true, true).unwrap();
            assert!(!shown.is_empty() && !state.hidden);
        }
    }

    #[test]
    fn macos_hover_pages_offer_only_whole_plain_addresses_on_the_active_page() {
        let text = format!(
            "{}\n资料 https://one.invalid/ok 和 https://two.invalid/b",
            "字".repeat(2046)
        );
        let pages = Pages::new(&text).unwrap();
        assert_eq!(pages.len(), 2);
        assert!(pages
            .page(&text, 0, false, false)
            .unwrap()
            .1
            .links
            .is_empty());
        let (shown, page) = pages.page(&text, 1, false, false).unwrap();
        assert_eq!(page.links.len(), 2);
        assert_eq!(&shown[page.links[1].range()], "https://two.invalid/b");
        for (rich, mask) in [(true, false), (false, true)] {
            assert!(pages.page(&text, 1, rich, mask).unwrap().1.links.is_empty());
        }
        let split = format!(
            "{} https://two.invalid/{}",
            "字".repeat(1500),
            "x".repeat(980)
        );
        let plan = Pages::new(&split).unwrap();
        for i in 0..plan.len() {
            assert!(plan
                .page(&split, i, false, false)
                .unwrap()
                .1
                .links
                .is_empty());
        }
    }
}
