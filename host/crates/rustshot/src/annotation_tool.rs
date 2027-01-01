//! Shared annotation tool identities and geometry capabilities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Crop,
    Edit,
    Rectangle,
    Ellipse,
    /// 三角形、菱形、五角星：按外接框生成的闭合直边多边形，描边/填充同椭圆。
    Triangle,
    Diamond,
    Star,
    Arrow,
    Pen,
    Mosaic,
    Highlighter,
    HighlighterRect,
    Polyline,
    Text,
    Watermark,
    Serial,
    Blur,
    MosaicBrush,
    BlurBrush,
    LocalFill,
    Spotlight,
    Eraser,
    PixelEraser,
    Lasso,
    /// 智能候选交互工具；文档效果仍使用 Mosaic / Blur。
    SmartMosaic,
}
impl Tool {
    pub fn draws(self) -> bool {
        !matches!(
            self,
            Self::Crop | Self::Edit | Self::Eraser | Self::Lasso | Self::SmartMosaic
        )
    }
    pub fn freehand(self) -> bool {
        matches!(
            self,
            Self::Pen
                | Self::Highlighter
                | Self::MosaicBrush
                | Self::BlurBrush
                | Self::PixelEraser
                | Self::LocalFill
        )
    }
    pub fn effect(self) -> bool {
        matches!(
            self,
            Self::Mosaic | Self::Blur | Self::MosaicBrush | Self::BlurBrush | Self::LocalFill
        )
    }
    pub fn text(self) -> bool {
        matches!(self, Self::Text | Self::Watermark)
    }
    /// 外接框决定几何的直边多边形形状。
    pub fn polygon(self) -> bool {
        matches!(self, Self::Triangle | Self::Diamond | Self::Star)
    }
    /// 可描边或填充的封闭形状（矩形、椭圆与多边形）。
    pub fn closed_shape(self) -> bool {
        matches!(self, Self::Rectangle | Self::Ellipse) || self.polygon()
    }
    /// 有圆角几何的区域工具统一开放参数、滚轮与对象拖柄。
    pub fn supports_radius(self) -> bool {
        matches!(
            self,
            Self::Rectangle | Self::HighlighterRect | Self::Spotlight | Self::Mosaic | Self::Blur
        )
    }
}
