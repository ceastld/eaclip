//! OCR 敏感格式候选：显式扫描一次；预览不修改 Scene、图片或剪贴板。
//! 格式通过不证明真实邮箱、电话号码或身份。几何只采用原词投影或完整 CTC 采样证据。
use crate::{
    annotation::{Bounds, Point},
    geometry::Rect,
    recognition::{
        geometry::Projection, graphemes, HorizontalDirection, RecognizedLine, RecognizedText,
        RecognizedWord, TextGeometry,
    },
};
use std::{collections::BTreeSet, ops::Range, sync::Arc};

const MAX_LINES: usize = 4096;
const MAX_WORDS: usize = 32768;
const MAX_QUADS: usize = 4096;
const MAX_COORDINATE: u32 = 1_000_000;

pub(crate) use crate::ocr_sensitive_formats::SensitiveKind;
use crate::ocr_sensitive_formats::{classify_line, MAX_CANDIDATES};
#[cfg(test)]
use crate::ocr_sensitive_formats::valid_national_id;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Candidate {
    pub(crate) id: usize,
    pub(crate) kind: SensitiveKind,
    /// 完整 OCR 正文中的半开 UTF-8 范围，不跨行。
    pub(crate) range: Range<usize>,
    pub(crate) line: usize,
    /// OCR 原图局部坐标。宿主统一映射到其 Document，不在这里平移。
    pub(crate) quads: Vec<[Point; 4]>,
}

/// 安装 OCR 时保留的未分类只读快照；不会再次识别或枚举候选。
pub(crate) struct Snapshot {
    recognized: RecognizedText,
}
impl Snapshot {
    pub(crate) fn from_recognized(source: &RecognizedText) -> Option<Self> {
        source_ready(source).then(|| Self {
            recognized: RecognizedText {
                text: source.text.clone(),
                regions: Vec::new(),
                words: source
                    .words
                    .iter()
                    .map(|word| RecognizedWord {
                        text: word.text.clone(),
                        rect: word.rect,
                        line: word.line,
                        horizontal_direction: word.horizontal_direction,
                        geometry: word.geometry,
                    })
                    .collect(),
                lines: source
                    .lines
                    .iter()
                    .map(|line| RecognizedLine {
                        text: line.text.clone(),
                        rect: line.rect,
                        horizontal_direction: line.horizontal_direction,
                        geometry: line.geometry,
                        graphemes: line.graphemes.clone(),
                    })
                    .collect(),
            },
        })
    }
    pub(crate) fn text(&self) -> &str {
        &self.recognized.text
    }
}

/// S 必须包含真实图像来源、OCR 安装身份和正文修订；仅图像坐标不足以防编辑后改回。
/// identity 是本次预览/选择意图身份；它不能代替宿主的正文安装和修订门。
pub(crate) struct Preview<S> {
    source: S,
    body: String,
    identity: Arc<()>,
    candidates: Vec<Candidate>,
    selected: Vec<bool>,
    active: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewNavigation {
    Previous,
    Next,
    First,
    Last,
}
impl<S: Clone + PartialEq> Preview<S> {
    /// 仅由用户显式点击调用一次；渲染、悬停及每帧绘制不调用此方法。
    pub(crate) fn new(source: S, snapshot: &Snapshot) -> Self {
        let candidates = candidates(&snapshot.recognized);
        let selected = vec![false; candidates.len()];
        let active = (!candidates.is_empty()).then_some(0);
        Self {
            source,
            body: snapshot.text().to_owned(),
            identity: Arc::new(()),
            candidates,
            selected,
            active,
        }
    }
    pub(crate) fn text(&self) -> &str {
        &self.body
    }
    pub(crate) fn candidates(&self) -> &[Candidate] {
        &self.candidates
    }
    pub(crate) fn identity(&self) -> &Arc<()> {
        &self.identity
    }
    pub(crate) fn current(&self, source: &S, body: &str, identity: &Arc<()>) -> bool {
        self.source == *source && self.body == body && Arc::ptr_eq(&self.identity, identity)
    }
    pub(crate) fn selected(&self, id: usize) -> bool {
        self.selected.get(id).copied().unwrap_or(false)
    }
    pub(crate) fn selected_count(&self) -> usize {
        self.candidates
            .iter()
            .filter(|c| self.selected(c.id))
            .count()
    }
    /// 列表项文案：勾选状态、格式类别、行号与原文。
    pub(crate) fn item_label(&self, candidate: &Candidate) -> String {
        let check = if self.selected(candidate.id) {
            "☑"
        } else {
            "☐"
        };
        let kind = match candidate.kind {
            SensitiveKind::Email => tr!("邮箱", "Email"),
            SensitiveKind::Phone => tr!("电话", "Phone"),
            SensitiveKind::NationalId => tr!("身份证", "ID number"),
        };
        let line = candidate.line + 1;
        let value = &self.text()[candidate.range.clone()];
        trf!(
            "{check} {kind} · 第 {line} 行：{value}",
            "{check} {kind} · line {line}: {value}"
        )
    }
    pub(crate) fn active(&self) -> Option<usize> {
        self.active
    }
    /// 活动项也是预览意图，变化后不能提交已按下的旧确认。
    pub(crate) fn set_active(&mut self, id: usize) -> bool {
        if id >= self.candidates.len() || self.active == Some(id) {
            return false;
        }
        self.active = Some(id);
        self.identity = Arc::new(());
        true
    }
    pub(crate) fn navigate(&mut self, navigation: PreviewNavigation) -> bool {
        let Some(active) = self.active else {
            return false;
        };
        let next = match navigation {
            PreviewNavigation::Previous => active.saturating_sub(1),
            PreviewNavigation::Next => (active + 1).min(self.candidates.len() - 1),
            PreviewNavigation::First => 0,
            PreviewNavigation::Last => self.candidates.len() - 1,
        };
        self.set_active(next)
    }
    pub(crate) fn toggle_active(&mut self) -> bool {
        let Some(active) = self.active else {
            return false;
        };
        self.set_selected(active, !self.selected(active))
    }
    pub(crate) fn select_all(&mut self) -> bool {
        if self.selected.iter().all(|selected| *selected) {
            return false;
        }
        self.selected.fill(true);
        self.identity = Arc::new(());
        true
    }
    /// 实际选择变化使已经按下的旧确认意图失效；相同值和无效 id 为 noop。
    pub(crate) fn set_selected(&mut self, id: usize, selected: bool) -> bool {
        let Some(old) = self.selected.get_mut(id) else {
            return false;
        };
        if *old == selected {
            return false;
        }
        *old = selected;
        self.identity = Arc::new(());
        true
    }
    /// 只准备合法局部区域；空选择为明确 noop，不创建 Document 历史。
    pub(crate) fn selected_regions(
        &self,
        source: &S,
        body: &str,
        identity: &Arc<()>,
    ) -> Option<Vec<Bounds>> {
        if !self.current(source, body, identity) {
            return None;
        }
        let mut regions = Vec::new();
        for candidate in &self.candidates {
            if !self.selected(candidate.id) {
                continue;
            }
            for &quad in &candidate.quads {
                let bounds = quad_bounds(quad)?;
                if !regions.contains(&bounds) {
                    regions.push(bounds);
                }
            }
        }
        Some(regions)
    }
}

/// 完整正文与行、词证据不一致时拒绝；无可信定位的格式不成为可遮盖候选。
pub(crate) fn candidates(source: &RecognizedText) -> Vec<Candidate> {
    if !source_ready(source) {
        return Vec::new();
    }
    let mut result = Vec::new();
    let mut offset = 0;
    let mut total_quads = 0;
    let mut classified = 0;
    let mut indexed_words = vec![Vec::new(); source.lines.len()];
    for word in &source.words {
        indexed_words[word.line].push(word);
    }
    for (index, line) in source.lines.iter().enumerate() {
        let Some(formats) = classify_line(&line.text) else {
            return Vec::new();
        };
        classified += formats.len();
        if classified > MAX_CANDIDATES {
            return Vec::new();
        }
        let words = &indexed_words[index];
        if let Some(ranges) = word_ranges(index, line, words) {
            for (kind, range) in formats {
                let Some(quads) = locate(line, index, words, &ranges, &range) else {
                    continue;
                };
                total_quads += quads.len();
                if total_quads > MAX_QUADS {
                    return Vec::new();
                }
                result.push(Candidate {
                    id: result.len(),
                    kind,
                    range: offset + range.start..offset + range.end,
                    line: index,
                    quads,
                });
            }
        }
        offset += line.text.len() + 1;
    }
    result
}

fn source_ready(source: &RecognizedText) -> bool {
    if source.text.is_empty()
        || source.text.len() > graphemes::MAX_SOURCE_BYTES
        || source.lines.is_empty()
        || source.lines.len() > MAX_LINES
        || source.words.len() > MAX_WORDS
    {
        return false;
    }
    let mut content = source.text.split('\n');
    let (mut words_bytes, mut groups, mut runs) = (0usize, 0usize, 0usize);
    for word in &source.words {
        if word.line >= source.lines.len() {
            return false;
        }
        words_bytes = words_bytes.saturating_add(word.text.len());
        if words_bytes > graphemes::MAX_SOURCE_BYTES {
            return false;
        }
    }
    for line in &source.lines {
        if content.next() != Some(line.text.as_str())
            || line.text.len() > graphemes::MAX_LINE_BYTES
            || line.text.chars().any(char::is_control)
        {
            return false;
        }
        if let Some(sampling) = &line.graphemes {
            groups = groups.saturating_add(sampling.grapheme_count());
            runs = runs.saturating_add(sampling.run_count());
            if groups > graphemes::MAX_TOTAL_GRAPHEMES || runs > graphemes::MAX_TOTAL_RUNS {
                return false;
            }
        }
    }
    content.next().is_none()
}

fn word_ranges(
    index: usize,
    line: &RecognizedLine,
    words: &[&RecognizedWord],
) -> Option<Vec<Range<usize>>> {
    let rect = line
        .rect
        .filter(|rect| rect.valid(MAX_COORDINATE, MAX_COORDINATE))?;
    if words.is_empty() {
        return None;
    }
    let (mut cursor, mut union) = (0, None);
    let mut ranges = Vec::with_capacity(words.len());
    let mut positions = BTreeSet::new();
    for word in words {
        if word.line != index
            || word.text.trim().is_empty()
            || word.text.chars().any(char::is_control)
            || !word.rect.valid(MAX_COORDINATE, MAX_COORDINATE)
            || word.horizontal_direction != line.horizontal_direction
            || !positions.insert((word.rect.x, word.rect.y, word.rect.width, word.rect.height))
        {
            return None;
        }
        let start = cursor + line.text.get(cursor..)?.find(&word.text)?;
        if !line
            .text
            .get(cursor..start)?
            .chars()
            .all(char::is_whitespace)
        {
            return None;
        }
        let end = start.checked_add(word.text.len())?;
        ranges.push(start..end);
        cursor = end;
        union = Some(match union {
            None => word.rect,
            Some(old) => union_rect(old, word.rect),
        });
    }
    (union == Some(rect) && line.text.get(cursor..)?.chars().all(char::is_whitespace))
        .then_some(ranges)
}

fn union_rect(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
}

fn locate(
    line: &RecognizedLine,
    index: usize,
    words: &[&RecognizedWord],
    ranges: &[Range<usize>],
    wanted: &Range<usize>,
) -> Option<Vec<[Point; 4]>> {
    let mut quads = Vec::new();
    let mut cursor = wanted.start;
    // 只在词内部分需要真实采样，不让可用词级定位依赖不存在的 CTC 字素。
    let mut sampling = None;
    for (word, range) in words.iter().zip(ranges) {
        let start = wanted.start.max(range.start);
        let end = wanted.end.min(range.end);
        if start >= end {
            continue;
        }
        if !line
            .text
            .get(cursor..start)?
            .chars()
            .all(char::is_whitespace)
        {
            return None;
        }
        if start == range.start && end == range.end {
            let projection = word.geometry?.validated_in(word.rect)?;
            let direction = if projection.point(1., 0.5).x < projection.point(0., 0.5).x {
                HorizontalDirection::RightToLeft
            } else {
                HorizontalDirection::LeftToRight
            };
            if direction != word.horizontal_direction {
                return None;
            }
            quad_bounds(projection.quad())?;
            quads.push(projection.quad());
        } else {
            if sampling.is_none() {
                let proof = line.graphemes.as_ref()?;
                sampling = Some((
                    Projection::new(proof.source_geometry())?,
                    proof.validated_bands(index, line, words)?,
                ));
            }
            let (projection, bands) = sampling.as_ref()?;
            let mut covered = start;
            for band in bands {
                if band.source_range.end <= start || band.source_range.start >= end {
                    continue;
                }
                if band.source_range.start != covered || band.source_range.end > end {
                    return None;
                }
                covered = band.source_range.end;
                let quad = [
                    projection.point(band.start, 0.),
                    projection.point(band.end, 0.),
                    projection.point(band.end, 1.),
                    projection.point(band.start, 1.),
                ];
                quad_bounds(quad)?;
                if !line
                    .text
                    .get(band.source_range.clone())?
                    .chars()
                    .all(char::is_whitespace)
                {
                    quads.push(quad);
                }
                if quads.len() > MAX_QUADS {
                    return None;
                }
            }
            if covered != end {
                return None;
            }
        }
        cursor = end;
    }
    if quads.is_empty()
        || !line
            .text
            .get(cursor..wanted.end)?
            .chars()
            .all(char::is_whitespace)
    {
        return None;
    }
    Some(quads)
}

fn quad_bounds(quad: [Point; 4]) -> Option<Bounds> {
    Projection::new(TextGeometry { quad })?;
    let (mut x, mut y, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for point in quad {
        if point.x < 0.
            || point.y < 0.
            || point.x > MAX_COORDINATE as f32
            || point.y > MAX_COORDINATE as f32
        {
            return None;
        }
        (x, y, right, bottom) = (
            x.min(point.x),
            y.min(point.y),
            right.max(point.x),
            bottom.max(point.y),
        );
    }
    (right > x && bottom > y).then_some(Bounds {
        x,
        y,
        width: right - x,
        height: bottom - y,
    })
}

#[cfg(test)]
#[path = "ocr_sensitive_tests.rs"]
mod tests;

#[cfg(test)]
mod keyboard_tests {
    use super::*;

    fn preview(values: &[&str]) -> Preview<u64> {
        let mut source = RecognizedText {
            text: values.join("\n"),
            regions: Vec::new(),
            words: Vec::new(),
            lines: Vec::new(),
        };
        for (line, value) in values.iter().enumerate() {
            let rect = Rect {
                x: 10,
                y: 20 + line as u32 * 30,
                width: 240,
                height: 20,
            };
            let geometry = TextGeometry {
                quad: [
                    Point {
                        x: 10.,
                        y: rect.y as f32,
                    },
                    Point {
                        x: 250.,
                        y: rect.y as f32,
                    },
                    Point {
                        x: 250.,
                        y: (rect.y + 20) as f32,
                    },
                    Point {
                        x: 10.,
                        y: (rect.y + 20) as f32,
                    },
                ],
            };
            source.words.push(RecognizedWord {
                text: (*value).into(),
                rect,
                line,
                horizontal_direction: HorizontalDirection::LeftToRight,
                geometry: Some(geometry),
            });
            source.lines.push(RecognizedLine {
                text: (*value).into(),
                rect: Some(rect),
                horizontal_direction: HorizontalDirection::LeftToRight,
                geometry: Some(geometry),
                graphemes: None,
            });
        }
        let snapshot = Snapshot::from_recognized(&source).unwrap();
        Preview::new(7, &snapshot)
    }

    #[test]
    fn sensitive_preview_keyboard_starts_unselected_and_navigates_bounded_candidates() {
        let mut preview = preview(&[
            "alice@example.test",
            "bob@example.test",
            "carol@example.test",
        ]);
        assert_eq!(preview.candidates().len(), 3);
        assert_eq!(preview.active(), Some(0));
        assert!(preview
            .candidates()
            .iter()
            .all(|candidate| !preview.selected(candidate.id)));
        assert!(!preview.navigate(PreviewNavigation::Previous));
        assert!(preview.navigate(PreviewNavigation::Next));
        assert_eq!(preview.active(), Some(1));
        assert!(preview.navigate(PreviewNavigation::Last));
        assert_eq!(preview.active(), Some(2));
        assert!(!preview.navigate(PreviewNavigation::Next));
        assert!(preview.navigate(PreviewNavigation::First));
        assert_eq!(preview.active(), Some(0));
        assert!(!preview.set_active(3));
    }

    #[test]
    fn sensitive_preview_keyboard_changes_invalidate_confirmation_and_preserve_text_geometry() {
        let mut preview = preview(&["alice@example.test", "bob@example.test"]);
        let text = preview.text().to_owned();
        let candidates = preview.candidates().to_vec();
        let pressed = Arc::clone(preview.identity());
        assert!(preview.navigate(PreviewNavigation::Last));
        assert!(!preview.current(&7, &text, &pressed));
        let active = Arc::clone(preview.identity());
        assert!(preview.toggle_active());
        assert!(!preview.selected(0));
        assert!(preview.selected(1));
        assert!(!preview.current(&7, &text, &active));
        let selected = Arc::clone(preview.identity());
        assert!(preview.select_all());
        assert!(!preview.current(&7, &text, &selected));
        let all = Arc::clone(preview.identity());
        assert!(!preview.select_all());
        assert!(preview.current(&7, &text, &all));
        assert!(!preview.current(&8, &text, &all));
        assert!(!preview.current(&7, "edited", &all));
        assert_eq!(preview.text(), text);
        assert_eq!(preview.candidates(), candidates);
    }

    #[test]
    fn sensitive_preview_keyboard_empty_batch_is_a_complete_noop() {
        let mut preview = preview(&["ordinary text"]);
        let identity = Arc::clone(preview.identity());
        assert!(preview.candidates().is_empty());
        assert_eq!(preview.active(), None);
        for navigation in [
            PreviewNavigation::Previous,
            PreviewNavigation::Next,
            PreviewNavigation::First,
            PreviewNavigation::Last,
        ] {
            assert!(!preview.navigate(navigation));
        }
        assert!(!preview.toggle_active());
        assert!(!preview.select_all());
        assert!(!preview.set_active(0));
        assert!(preview.current(&7, "ordinary text", &identity));
        assert_eq!(
            preview.selected_regions(&7, "ordinary text", &identity),
            Some(Vec::new())
        );
    }
}
