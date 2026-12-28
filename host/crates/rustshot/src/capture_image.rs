//! Raw top-left BGRA pixels shared by DXGI and ScreenCaptureKit.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub readback_ms: f64,
}
