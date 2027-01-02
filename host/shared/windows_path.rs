//! Expand names on an already checked local path without resolving junctions.
//! Never use these calls on historical aliases or untrusted external locators.
use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

type Convert = unsafe extern "system" fn(*const u16, *mut u16, u32) -> u32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLongPathNameW(input: *const u16, output: *mut u16, size: u32) -> u32;
    fn GetShortPathNameW(input: *const u16, output: *mut u16, size: u32) -> u32;
}

pub(crate) fn long_path(path: &Path) -> Result<PathBuf, String> {
    convert(path, GetLongPathNameW)
}

/// Only expand the requested name on mismatch. The independently obtained
/// handle name must still pass the caller's own validation and comparison.
pub(crate) fn matches_existing(expected: &Path, matches: impl Fn(&Path) -> bool) -> bool {
    matches(expected) || long_path(expected).is_ok_and(|long| matches(&long))
}

pub(crate) fn short_path(path: &Path) -> Result<PathBuf, String> {
    convert(path, GetShortPathNameW)
}

fn convert(path: &Path, convert_name: Convert) -> Result<PathBuf, String> {
    let mut input: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // Win32 name conversion can still enforce MAX_PATH even when std::fs
    // already opened this drive path. Keep the prefix private to the API call.
    const PREFIX: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
    let extended = input.len() > 260 && input.get(1) == Some(&(b':' as u16));
    if extended {
        for unit in &mut input {
            if *unit == b'/' as u16 {
                *unit = b'\\' as u16;
            }
        }
        input.splice(..0, PREFIX);
    }
    let mut output = vec![0; input.len().max(260)];
    loop {
        // SAFETY: input is NUL-terminated and the writable length is in UTF-16 units.
        let len = unsafe { convert_name(input.as_ptr(), output.as_mut_ptr(), output.len() as u32) }
            as usize;
        if len == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        if len < output.len() {
            let mut name = &output[..len];
            if extended {
                name = name.strip_prefix(&PREFIX).ok_or("invalid_extended_path")?;
            }
            return Ok(PathBuf::from(OsString::from_wide(name)));
        }
        output.resize(len + 1, 0);
    }
}
