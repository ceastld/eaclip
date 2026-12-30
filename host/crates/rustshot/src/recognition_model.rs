//! Provider-independent text geometry shared by Windows OCR and macOS Vision.
use crate::geometry::Rect;

#[cfg(target_os = "macos")]
#[path = "recognition_layout.rs"]
pub mod layout;

#[path = "recognition_table.rs"]
pub mod table;

#[path = "recognition_geometry.rs"]
pub mod geometry;
pub use geometry::TextGeometry;

#[path = "recognition_graphemes.rs"]
pub mod graphemes;
pub use graphemes::GraphemeSampling;

/// 原图轴对齐框内的水平停点方向；不代表 Unicode 双向排版或精确字符投影。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HorizontalDirection {
    #[default]
    LeftToRight,
    RightToLeft,
}

impl HorizontalDirection {
    pub(crate) fn wire_name(self) -> &'static str {
        match self {
            Self::LeftToRight => "ltr",
            Self::RightToLeft => "rtl",
        }
    }
}

#[derive(Clone)]
pub struct RecognizedWord {
    pub text: String,
    pub rect: Rect,
    pub line: usize,
    pub horizontal_direction: HorizontalDirection,
    /// 阅读坐标有序的原图裁行投影；词宽来自 CTC 估算，不是精确墨迹字框。
    pub geometry: Option<TextGeometry>,
}
#[derive(Clone)]
pub struct RecognizedLine {
    pub text: String,
    /// 原图中的词框联合范围；缺失或无效词框不冒充完整行的几何证据。
    pub rect: Option<Rect>,
    pub horizontal_direction: HorizontalDirection,
    /// 完整裁行四角及阅读轴；不表示自动版面重排或 Unicode 双向排版。
    pub geometry: Option<TextGeometry>,
    /// 可选的完整来源字素采样证据；缺失或绑定失效时保留原估算路线。
    pub graphemes: Option<GraphemeSampling>,
}
#[derive(Clone)]
pub struct RecognizedText {
    pub text: String,
    pub regions: Vec<Rect>,
    pub words: Vec<RecognizedWord>,
    pub lines: Vec<RecognizedLine>,
}

impl RecognizedText {
    #[cfg(target_os = "macos")]
    pub fn copy_layout(&self) -> layout::OcrCopyLayout {
        layout::OcrCopyLayout::new(self)
    }

    /// 仅为完整可信短矩阵生成 TSV；不改原文／几何，不适用时保持普通复制路线。
    pub fn copy_table(&self) -> Option<table::OcrTableCopy> {
        table::OcrTableCopy::new(self)
    }
}
