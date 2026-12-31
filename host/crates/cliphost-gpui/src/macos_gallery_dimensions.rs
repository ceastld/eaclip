//! Dimension searches are explicit. Ordinary name and date filters must
//! never stat a catalog's originals or inspect media on the UI thread.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Dimensions {
    width: Option<u32>,
    height: Option<u32>,
}

fn axis(text: &str) -> Option<Option<u32>> {
    if text.is_empty() {
        return Some(None);
    }
    if text.len() > 5 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let pixels = text.parse().ok()?;
    (1..=65536).contains(&pixels).then_some(Some(pixels))
}

impl Dimensions {
    fn parse(term: &str) -> Option<Self> {
        let (width, height) = term.split_once(['x', 'X', '×'])?;
        let width = axis(width)?;
        let height = axis(height)?;
        (width.is_some() || height.is_some()).then_some(Self { width, height })
    }

    fn matches(self, size: (u32, u32)) -> bool {
        self.width.is_none_or(|w| w == size.0) && self.height.is_none_or(|h| h == size.1)
    }
}

pub(super) fn take_filters(
    terms: &mut Vec<String>,
    masked: bool,
    category: Category,
) -> Vec<Dimensions> {
    let mut filters = Vec::new();
    if !masked && !category.pins() {
        terms.retain(|term| match Dimensions::parse(term) {
            Some(filter) => {
                filters.push(filter);
                false
            }
            None => true,
        });
    }
    filters
}

struct Measured {
    size: (u32, u32),
    #[cfg(target_os = "macos")]
    hit: Option<files::DimensionHit>,
}

fn measure(origin: Origin) -> Option<Measured> {
    match origin {
        #[cfg(target_os = "macos")]
        Origin::File(entry) => files::measure_dimensions(&entry).map(|hit| Measured {
            size: hit.size,
            hit: Some(hit),
        }),
        #[cfg(target_os = "macos")]
        Origin::Pin(_) => None,
        #[cfg(any(test, debug_assertions))]
        Origin::Sample(seed) => Some(Measured {
            size: match seed {
                2 => (1920, 1080),
                0 => (1280, 800),
                _ => (640, 480),
            },
            #[cfg(target_os = "macos")]
            hit: None,
        }),
    }
}

fn retain_current(
    matches: &mut Vec<usize>,
    sizes: &mut HashMap<usize, (u32, u32)>,
    valid: Option<&[bool]>,
) {
    let Some(valid) = valid.filter(|flags| flags.len() == matches.len()) else {
        matches.clear();
        sizes.clear();
        return;
    };
    let mut flags = valid.iter();
    matches.retain(|index| {
        if flags.next() == Some(&true) {
            true
        } else {
            sizes.remove(index);
            false
        }
    });
}

impl Panel {
    fn scanning(&self, scan: u64, cx: &App) -> bool {
        self.measurement == Some(scan) && !self.masked() && self.current(cx)
    }

    pub(super) fn measure_matches(
        &mut self,
        candidates: Vec<usize>,
        filters: Vec<Dimensions>,
        keep: Option<Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        let scan = self.view_generation;
        self.measurement = Some(scan);
        self.visible.clear();
        self.wanted.clear();
        self.selection = Selection::default();
        cx.notify();
        cx.spawn(async move |this, cx| {
            // A new query cancels the next lookup. Only a single bounded
            // metadata read can be in flight when the page is retired.
            Timer::after(Duration::from_millis(230)).await;
            let mut matches = Vec::new();
            let mut sizes = HashMap::new();
            #[cfg(target_os = "macos")]
            let mut hits = Vec::new();
            for index in candidates {
                let Ok(Some(origin)) = this.update(cx, |panel, cx| {
                    if !panel.scanning(scan, cx) {
                        return None;
                    }
                    panel.entries.get(index).map(|row| row.origin.clone())
                }) else {
                    return;
                };
                let size = cx
                    .background_executor()
                    .spawn(async move { measure(origin) })
                    .await;
                if let Some(measured) =
                    size.filter(|item| filters.iter().all(|filter| filter.matches(item.size)))
                {
                    matches.push(index);
                    sizes.insert(index, measured.size);
                    #[cfg(target_os = "macos")]
                    if let Some(hit) = measured.hit {
                        hits.push(hit);
                    }
                }
            }
            // A file found early in the scan may have moved while later
            // videos were being measured. Fixtures never enter the provider.
            #[cfg(target_os = "macos")]
            if !hits.is_empty() {
                if !matches!(this.update(cx, |panel, cx| panel.scanning(scan, cx)), Ok(true)) {
                    return;
                }
                let valid = cx
                    .background_executor()
                    .spawn(async move { files::current_dimension_hits(&hits) })
                    .await;
                retain_current(&mut matches, &mut sizes, valid.as_deref());
            }
            let _ = this.update(cx, |panel, cx| {
                // Publish the ordered list and its selection together. A
                // partial result must never become a Select All target.
                if panel.scanning(scan, cx) {
                    panel.measurement = None;
                    panel.dimensions = sizes;
                    panel.publish_filter(matches, keep.as_deref(), cx);
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_embedded_gallery_dimensions_require_explicit_axes_and_complete_matches() {
        for word in ["1920x1080", "1920×1080", "1920X1080", "1920x", "x1080"] {
            assert!(Dimensions::parse(word).unwrap().matches((1920, 1080)));
        }
        for word in [
            "x",
            "1080",
            "2026-12-31",
            "1920xx1080",
            "0x1",
            "65537x1",
            "Widthx1",
            "x+1",
            "1x2.png",
        ] {
            assert!(Dimensions::parse(word).is_none(), "{word}");
        }
        let mut query = vec!["视频".into(), "1920x".into(), "×1080".into(), "今天".into()];
        let filters = take_filters(&mut query, false, Category::Videos);
        assert_eq!(query, ["视频", "今天"]);
        assert_eq!(filters.len(), 2);
        assert!(filters.iter().all(|f| f.matches((1920, 1080))));
        assert!(!filters.iter().all(|f| f.matches((1920, 10800))));
        assert!(!filters.iter().all(|f| f.matches((1080, 1920))));

        let mut matches = vec![8, 2, 5];
        let mut sizes = HashMap::from([(8, (1, 2)), (2, (1, 2)), (5, (1, 2))]);
        retain_current(&mut matches, &mut sizes, Some(&[true, false, true]));
        assert_eq!(matches, [8, 5]);
        assert!(!sizes.contains_key(&2) && sizes.len() == 2);
        retain_current(&mut matches, &mut sizes, None);
        assert!(matches.is_empty() && sizes.is_empty());
    }

    #[test]
    fn macos_embedded_gallery_dimensions_skip_masked_search_and_both_pin_lists() {
        for (masked, category) in [
            (true, Category::Library),
            (true, Category::Images),
            (true, Category::Videos),
            (true, Category::Starred),
            (false, Category::Pins),
            (false, Category::Closed),
        ] {
            let mut terms = vec!["1920x1080".into()];
            assert!(take_filters(&mut terms, masked, category).is_empty());
            assert_eq!(terms, ["1920x1080"]);
        }
    }
}
