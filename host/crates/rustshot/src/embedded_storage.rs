//! 向宿主提供实际使用的本机目录。只解析路径，不打开图库、清理历史或创建文件。
use std::path::PathBuf;

pub struct Directories {
    pub history: PathBuf,
    pub pins: PathBuf,
    pub recordings: PathBuf,
    pub closed_pins: PathBuf,
}

/// 使用当前活动数据根，包含便携或隔离运行时指定的目录。
pub fn directories() -> Directories {
    let root = crate::preferences::data_dir();
    Directories {
        history: root.join("history"),
        pins: root.join("pin-workspace"),
        recordings: crate::recording::library_dir(),
        closed_pins: root.join("closed-pins"),
    }
}
