//! File-only Windows OCR. The caller pins the installation and image until we return.
use crate::i18n::tr;
use serde::Deserialize;
use std::{
    io::Read,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{ERROR_BROKEN_PIPE, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        Pipes::PeekNamedPipe,
        Threading::{WaitForSingleObject, CREATE_NO_WINDOW},
    },
};

const TIMEOUT: Duration = Duration::from_secs(30);
const OUTPUT_LIMIT: usize = 8 * 1024 * 1024;
const TEXT_LIMIT: usize = 64 * 1024;

fn invalid() -> String {
    tr(
        "无法读取 RaiShot 的识别结果。",
        "Could not read the RaiShot OCR result.",
    )
    .into()
}

fn timeout() -> String {
    tr("RaiShot 文字识别超时。", "RaiShot OCR timed out.").into()
}

fn failed() -> String {
    tr(
        "文字识别失败，请检查图片和 Windows OCR 语言包。",
        "OCR failed. Check the image and Windows OCR language packs.",
    )
    .into()
}

fn command(exe: &Path, image: &Path) -> Result<Command, String> {
    #[cfg(feature = "fusion")]
    let trusted = super::install::is_current(exe);
    #[cfg(not(feature = "fusion"))]
    let trusted = exe
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("raishot-cli.exe"));
    if !exe.is_absolute() || !image.is_absolute() || !trusted {
        return Err(invalid());
    }
    let mut cmd = Command::new(exe);
    cmd.current_dir(exe.parent().ok_or_else(invalid)?)
        .arg("--ocr-file")
        .arg(image)
        .args(["--ocr-provider", "windows"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        // Errors can contain the input file name. Never capture or forward them.
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0);
    Ok(cmd)
}

// A blocking read_to_end (or joining such a reader) can outlive the deadline.
// The sole reader only asks for bytes already in the pipe. Check the deadline
// even when output never stops, and keep draining while the child is running.
fn read_output(
    mut pipe: impl Read + AsRawHandle,
    end: Instant,
    limit: usize,
) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        if Instant::now() >= end {
            return Err(timeout());
        }
        let mut pending = 0u32;
        // SAFETY: pipe owns a live read handle throughout the call and pending is writable.
        let peek = unsafe {
            PeekNamedPipe(
                HANDLE(pipe.as_raw_handle()),
                None,
                0,
                None,
                Some(&mut pending),
                None,
            )
        };
        match peek {
            Err(e) if e.code() == ERROR_BROKEN_PIPE.to_hresult() => return Ok(output),
            Err(_) => return Err(invalid()),
            Ok(()) if pending == 0 => {
                std::thread::sleep(Duration::from_millis(3));
                continue;
            }
            _ => {}
        }
        if pending as usize > limit - output.len() {
            return Err(tr(
                "RaiShot 识别结果过大，请缩小图片范围。",
                "The OCR result is too large. Crop the image and try again.",
            )
            .into());
        }
        let n = chunk.len().min(pending as usize);
        let read = pipe.read(&mut chunk[..n]).map_err(|_| invalid())?;
        if read == 0 {
            return Ok(output);
        }
        output.extend_from_slice(&chunk[..read]);
    }
}

fn wait(child: &mut Child, millis: u32) -> Result<bool, String> {
    // SAFETY: Child owns this process handle. Never issue an unbounded wait.
    match unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), millis) } {
        WAIT_OBJECT_0 => child
            .try_wait()
            .ok()
            .flatten()
            .map(|s| s.success())
            .ok_or_else(invalid),
        WAIT_TIMEOUT => Err(timeout()),
        _ => Err(invalid()),
    }
}

fn parse(success: bool, output: &[u8]) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Receipt {
        kind: String,
        provider: String,
        text: String,
    }
    if !success {
        return Err(failed());
    }
    let json = std::str::from_utf8(output).map_err(|_| invalid())?;
    if !json.trim_start().starts_with('{') {
        return Err(invalid());
    }
    // Ignore the optional layout and geometry, keeping only the original text.
    let result: Receipt = serde_json::from_str(json).map_err(|_| invalid())?;
    if result.kind != "ocr" || result.provider != "windows" || result.text.contains('\0') {
        return Err(invalid());
    }
    if result.text.len() > TEXT_LIMIT {
        return Err(tr(
            "识别文字超过 64 KiB，请缩小图片范围。",
            "Recognized text exceeds 64 KiB. Crop the image and try again.",
        )
        .into());
    }
    if result.text.trim().is_empty() {
        return Err(tr(
            "图片中没有识别到文字。",
            "No text was recognized in this image.",
        )
        .into());
    }
    Ok(result.text)
}

pub(super) fn recognize(exe: &Path, image: &Path) -> Result<String, String> {
    let end = Instant::now() + TIMEOUT;
    let mut child = command(exe, image)?
        .spawn()
        .map_err(|_| tr("无法启动文字识别。", "Could not start text recognition.").to_owned())?;
    let result = (|| {
        let bytes = read_output(child.stdout.take().ok_or_else(invalid)?, end, OUTPUT_LIMIT)?;
        let left = end.saturating_duration_since(Instant::now());
        let ok = wait(&mut child, left.as_millis() as u32)?;
        Ok((ok, bytes))
    })();
    match result {
        Ok((success, bytes)) => parse(success, &bytes),
        Err(reason) => {
            let _ = child.kill();
            if wait(&mut child, 2_000).is_err() {
                return Err(tr(
                    "无法确认 RaiShot 识别进程已退出。",
                    "Could not confirm the RaiShot OCR process exited.",
                )
                .into());
            }
            Err(reason)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        ffi::OsStr,
        io::{pipe, Write},
    };

    #[test]
    fn only_windows_file_ocr_is_requested() {
        #[cfg(feature = "fusion")]
        let current = std::env::current_exe().unwrap();
        #[cfg(feature = "fusion")]
        let exe = current.as_path();
        #[cfg(not(feature = "fusion"))]
        let exe = Path::new(r"C:\Program Files\RaiShot\raishot-cli.exe");
        let image = Path::new(r"C:\images\中文 & 1.png");
        let cmd = command(exe, image).unwrap();
        assert_eq!(cmd.get_program(), exe.as_os_str());
        assert_eq!(cmd.get_current_dir(), exe.parent());
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            [
                OsStr::new("--ocr-file"),
                image.as_os_str(),
                OsStr::new("--ocr-provider"),
                OsStr::new("windows"),
            ]
        );
        assert!(command(exe, Path::new("--capture")).is_err());
        assert!(command(&exe.with_file_name("raishot-gpui.exe"), image).is_err());
        #[cfg(feature = "fusion")]
        assert!(command(&exe.with_file_name("raishot-cli.exe"), image).is_err());
    }

    #[test]
    fn preserves_original_lines_and_counts_utf8_bytes() {
        let receipt = |text: &str| {
            serde_json::to_vec(&serde_json::json!({
                "kind":"ocr", "provider":"windows", "text":text, "copy":{"text":"different"},
                "regions":[], "lines":[], "words":[]
            }))
            .unwrap()
        };
        let original = "  中文 \r\n\n A\tB \n";
        assert_eq!(parse(true, &receipt(original)).unwrap(), original);
        assert_eq!(parse(false, &receipt(original)).unwrap_err(), failed());
        let full = "字".repeat(TEXT_LIMIT / 3) + "x";
        assert_eq!(parse(true, &receipt(&full)).unwrap().len(), TEXT_LIMIT);
        assert!(parse(true, &receipt(&(full + "x"))).is_err());
        assert!(parse(true, &receipt(" \n\t ")).is_err());
        assert!(parse(true, &receipt("a\0b")).is_err());
    }

    #[test]
    fn malformed_responses_are_never_echoed() {
        for sample in [
            r#"{"kind":"ocr","provider":"ppocr","text":"secret"}"#,
            r#"{"kind":"table","provider":"windows","text":"secret"}"#,
            r#"{"kind":"ocr","provider":"windows","text":"secret","text":"other"}"#,
            r#"{"kind":"ocr","provider":"windows","text":"secret"}{}"#,
            r#"{"kind":"ocr","provider":"windows","text":["secret"]}"#,
            r#"["ocr","windows","secret"]"#,
            "secret",
        ] {
            assert!(!parse(true, sample.as_bytes())
                .unwrap_err()
                .contains("secret"));
        }
        assert!(parse(true, &[0xff]).is_err());
    }

    #[test]
    fn pipe_drains_before_exit_and_stops_at_limit_or_deadline() {
        let (reader, mut writer) = pipe().unwrap();
        let data = vec![7; 128 * 1024];
        let feed = data.clone();
        let sender = std::thread::spawn(move || writer.write_all(&feed));
        let end = Instant::now() + Duration::from_secs(5);
        assert_eq!(read_output(reader, end, data.len()).unwrap(), data);
        sender.join().unwrap().unwrap();

        let (reader, mut writer) = pipe().unwrap();
        writer.write_all(b"12345").unwrap();
        let end = Instant::now() + Duration::from_secs(2);
        let error = read_output(reader, end, 4).unwrap_err();
        assert_ne!(error, timeout());
        drop(writer);

        let (reader, _open_writer) = pipe().unwrap();
        let end = Instant::now() + Duration::from_millis(12);
        assert_eq!(
            read_output(reader, end, OUTPUT_LIMIT).unwrap_err(),
            timeout()
        );
    }
}
