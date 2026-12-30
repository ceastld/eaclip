//! Shared image commands for the clipboard history menu and its settings.
use crate::{dto::ClipConfigDto, i18n::Text};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Primary,
    Secondary,
    Hidden,
}

impl Placement {
    pub(crate) const fn token(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
            Self::Hidden => "hidden",
        }
    }

    fn parse(value: &Value) -> Option<Self> {
        let raw = value.as_str()?;
        [Self::Primary, Self::Secondary, Self::Hidden]
            .into_iter()
            .find(|item| item.token().eq_ignore_ascii_case(raw))
    }
}

#[derive(Clone, Copy)]
pub struct Tool {
    pub key: &'static str,
    pub field: &'static str,
    pub label: Text,
    default: Placement,
}

impl Tool {
    pub fn placement(&self, config: &Value) -> Placement {
        self.resolve(config.get("imageMenu").and_then(|menu| menu.get(self.key)))
    }

    pub(crate) fn resolve(&self, value: Option<&Value>) -> Placement {
        value.and_then(Placement::parse).unwrap_or(self.default)
    }
}

const fn tool(key: &'static str, field: &'static str, label: Text, default: Placement) -> Tool {
    Tool {
        key,
        field,
        label,
        default,
    }
}

use Placement::{Primary, Secondary};

// Keep menu and settings order stable. The separate RaiShot build supports
// the original single-image commands only.
#[rustfmt::skip]
pub const TOOLS: &[Tool] = &[
    #[cfg(feature = "fusion")]
    tool("raishot-pin", "ImageMenuPin", Text("贴到屏幕", "Pin to screen"), Primary),
    #[cfg(not(feature = "fusion"))]
    tool("raishot-pin", "ImageMenuPin", Text("RaiShot 贴图", "Pin with RaiShot"), Primary),
    #[cfg(feature = "fusion")]
    tool("raishot-edit", "ImageMenuEdit", Text("标注图片", "Annotate image"), Primary),
    #[cfg(not(feature = "fusion"))]
    tool("raishot-edit", "ImageMenuEdit", Text("用 RaiShot 编辑", "Edit with RaiShot"), Primary),
    #[cfg(feature = "fusion")]
    tool("image-adjust", "ImageMenuAdjust", Text("调整大小与格式…", "Resize & convert…"), Primary),
    #[cfg(feature = "fusion")]
    tool("image-compare", "ImageMenuCompare", Text("对比图片", "Compare images"), Primary),
    #[cfg(feature = "fusion")]
    tool("image-collage", "ImageMenuCollage", Text("拼接图片", "Stitch images"), Primary),
    #[cfg(feature = "fusion")]
    tool("raishot-ocr", "ImageMenuOcr", Text("图片识别并收藏…", "Read image and save text…"), Secondary),
    #[cfg(not(feature = "fusion"))]
    tool("raishot-ocr", "ImageMenuOcr", Text("识别文字并收藏…", "Recognize and save text…"), Secondary),
    #[cfg(feature = "fusion")]
    tool("image-view", "ImageMenuView", Text("查看大图", "View full image"), Secondary),
    #[cfg(feature = "fusion")]
    tool("image-split", "ImageMenuSplit", Text("分割图片", "Split image"), Secondary),
    #[cfg(feature = "fusion")]
    tool("image-measure", "ImageMenuMeasure", Text("取色与测量", "Color & measure"), Secondary),
    #[cfg(feature = "fusion")]
    tool("image-barcode", "ImageMenuBarcode", Text("识别条码", "Read barcodes"), Secondary),
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    tool("image-table", "ImageMenuTable", Text("识别表格…", "Recognize table…"), Secondary),
    #[cfg(feature = "fusion")]
    tool("image-pdf", "ImageMenuPdf", Text("转为 PDF", "Convert to PDF"), Secondary),
    #[cfg(feature = "fusion")]
    tool("image-batch", "ImageMenuBatch", Text("批量导出", "Batch export"), Secondary),
    tool("copy-as-gif", "ImageMenuCopyGif", Text("复制为 GIF", "Copy as GIF"), Secondary),
];

/// The settings form saves individual fields. Ignore unknown commands and
/// invalid values without disturbing previous choices or other builds' tools.
pub(crate) fn apply_settings(cfg: &mut ClipConfigDto, values: &Value) {
    for tool in TOOLS {
        if let Some(place) = values.get(tool.field).and_then(Placement::parse) {
            cfg.image_menu.insert(tool.key.into(), place.token().into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashSet;

    #[test]
    fn image_menu_has_unique_tools_and_safe_defaults() {
        let mut keys = HashSet::new();
        let mut fields = HashSet::new();
        for tool in TOOLS {
            assert!(keys.insert(tool.key));
            assert!(fields.insert(tool.field));
            let expected = match tool.key {
                "raishot-pin" | "raishot-edit" | "image-adjust" | "image-compare" | "image-collage" => Primary,
                _ => Secondary,
            };
            assert_eq!(tool.placement(&Value::Null), expected);
            let invalid = json!({"imageMenu": {(tool.key): "unrecognized"}});
            assert_eq!(tool.placement(&invalid), expected);
        }
        let expected = if cfg!(feature = "fusion") { 13 + usize::from(cfg!(target_os = "macos")) } else { 4 };
        assert_eq!(keys.len(), expected);
    }
}
