//! Companion to scripts/bench_history_ocr.py. Consume length-prefixed encoded
//! images in one process. Return timings and marker counts, never recognized text.
use std::io::{self, Read, Write};
use std::time::Instant;

fn main() -> io::Result<()> {
    let session = rustshot::embedded::HistoryOcr::start()
        .ok_or_else(|| io::Error::other("Windows OCR is unavailable"))?;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    loop {
        let mut header = [0; 4];
        input.read_exact(&mut header)?;
        let len = u32::from_le_bytes(header) as usize;
        if len == 0 {
            return Ok(());
        }
        if len > 16 * 1024 * 1024 {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        let mut bytes = vec![0; len];
        input.read_exact(&mut bytes)?;
        let start = Instant::now();
        let text = session.recognize(&bytes);
        let ms = start.elapsed().as_secs_f64() * 1000.;
        let ok = text.is_ok();
        let value = text.unwrap_or_default();
        let compact: String = value
            .chars()
            .filter(|c| !c.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect();
        let result = serde_json::json!({
            "ok": ok, "ms": ms, "chars": compact.chars().filter(|c| c.is_alphanumeric()).count(),
            "zh": compact.matches("剪贴板").count(), "en": compact.matches("search").count(),
            "nonempty": !compact.is_empty()
        });
        writeln!(output, "{result}")?;
        output.flush()?;
    }
}
