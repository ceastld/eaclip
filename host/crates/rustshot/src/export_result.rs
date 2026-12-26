//! 文件结果使用原PNG行编码与PendingFile，不覆盖目标，不额外保留整张编码缓冲。
use super::{write_png_pixels, PendingFile};
use crate::{capture::Image, Result};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::Path,
    time::Instant,
};

struct Sink {
    file: File,
    bytes: u64,
    limit: u64,
    deadline: Instant,
    hash: Sha256,
}
impl Write for Sink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if Instant::now() >= self.deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "图像结果已到期"));
        }
        if data.len() as u64 > self.limit.saturating_sub(self.bytes) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "PNG结果超过限额",
            ));
        }
        let n = self.file.write(data)?;
        self.bytes += n as u64;
        self.hash.update(&data[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
pub(crate) fn save_new_png(
    image: &Image,
    path: &Path,
    limit: u64,
    deadline: Instant,
) -> Result<(u64, String)> {
    if Instant::now() >= deadline {
        return Err("图像结果已到期".into());
    }
    let pending = PendingFile::new(path)?;
    // 使用已create_new认领的原暂存文件，不改为调用者任意指定的临时路径。
    let file = OpenOptions::new().write(true).open(&pending.temp)?;
    let mut sink = Sink {
        file,
        bytes: 0,
        limit,
        deadline,
        hash: Sha256::new(),
    };
    write_png_pixels(
        image.width,
        image.height,
        &image.bgra,
        &mut sink,
        png::Compression::Fast,
    )?;
    sink.flush()?;
    sink.file.sync_all()?;
    if sink.bytes == 0 || sink.file.metadata()?.len() != sink.bytes {
        return Err("PNG结果长度不一致".into());
    }
    let bytes = sink.bytes;
    let digest = format!("{:x}", sink.hash.clone().finalize());
    drop(sink);
    // 复用原有无覆盖原子提交及Drop清理；提交后不按迟到取消删除已发生的结果。
    if !pending.commit_if(path, false, || Instant::now() < deadline)? {
        return Err("图像结果在提交前已到期".into());
    }
    Ok((bytes, digest))
}
