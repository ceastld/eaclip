//! Shared annotation tool identities and geometry capabilities.

/// Dash and gap distances in image pixels. Keeping the period explicit
/// preserves the accumulated phase at every pen and polyline vertex.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StrokeDash {
    pub paint: f32,
    pub period: f32,
}

#[cfg_attr(target_os = "macos", no_mangle)]
pub(crate) extern "C" fn rustshot_stroke_dash(width: f32) -> StrokeDash {
    let paint = width * 3. + 2.;
    let period = width * 5. + 4.;
    if width.is_finite() && width > 0. && period.is_finite() && paint < period {
        StrokeDash { paint, period }
    } else {
        StrokeDash {
            paint: 0.,
            period: 0.,
        }
    }
}

#[test]
fn shared_stroke_dash_preserves_fractional_ink_and_gap_lengths() {
    for (width, paint, gap) in [
        (0.5, 3.5, 3.),
        (1., 5., 4.),
        (3.25, 11.75, 8.5),
        (16., 50., 34.),
    ] {
        let dash = rustshot_stroke_dash(width);
        assert_eq!(dash.paint, paint);
        assert_eq!(dash.period - dash.paint, gap);
    }
}

#[test]
fn shared_stroke_dash_rejects_unusable_widths() {
    for width in [f32::NAN, f32::INFINITY, f32::MAX, -0.5, 0.] {
        assert_eq!(
            rustshot_stroke_dash(width),
            StrokeDash {
                paint: 0.,
                period: 0.
            }
        );
    }
}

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
    /// 水印和局部填充参与合成、撤销，但不作为可变换的画布对象。
    pub fn selectable(self) -> bool {
        self.draws() && !matches!(self, Self::Watermark | Self::LocalFill)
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
