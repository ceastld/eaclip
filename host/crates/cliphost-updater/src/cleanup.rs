//! Shared deletion boundary. Only enumerate known directories, never recurse or
//! follow a path supplied by a manifest, a journal or a previous update result.
use crate::{invalid, package, Result};
use std::{fs, path::Path};

pub(crate) const KEEP_VERSIONS: usize = 2;

pub(crate) fn entries(root: &Path) -> Result<fs::ReadDir> {
    alinko_updater::transaction::plain(root)?;
    package::reject_links(root)?;
    Ok(fs::read_dir(root)?)
}

pub(crate) fn files(root: &Path, allowed: impl Fn(&str) -> bool) -> Result<Vec<String>> {
    let mut files = Vec::new();
    for entry in entries(root)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| invalid("文件名无效"))?;
        if !allowed(&name) || !entry.file_type()?.is_file() {
            return Err(invalid("缓存中有未知文件"));
        }
        package::reject_links(&entry.path())?;
        files.push(name);
    }
    Ok(files)
}

pub(crate) fn payload_file(name: &str) -> bool {
    package::safe_name(name) || package::METADATA.contains(&name)
}

pub(crate) fn remove_flat(root: &Path, allowed: impl Fn(&str) -> bool) -> Result<()> {
    let names = files(root, allowed)?;
    for name in names {
        let path = root.join(name);
        package::reject_links(&path)?;
        fs::remove_file(path)?;
    }
    fs::remove_dir(root)?;
    Ok(())
}
