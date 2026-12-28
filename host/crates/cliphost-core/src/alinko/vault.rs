//! Windows-user protected storage, separate from clipboard exports and sync roots.
use super::{Error, Result, Session, CLIENT_ID, ISSUER};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};

const LIMIT: usize = 128 * 1024;

#[derive(Clone)]
pub(super) struct Vault {
    file: PathBuf,
    entropy: Vec<u8>,
}

impl Vault {
    pub(super) fn local_directory() -> Result<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join("Alinko/BetterClip"))
            .ok_or(Error::Storage)
    }

    pub fn local(root: &Path) -> Result<Self> {
        Ok(Self::under(&Self::local_directory()?, root))
    }

    #[cfg(all(test, windows))]
    pub(super) fn file(&self) -> &Path {
        &self.file
    }

    pub(super) fn under(directory: &Path, root: &Path) -> Self {
        let scope = blake3::hash(root.as_os_str().as_encoded_bytes())
            .to_hex()
            .to_string();
        Self {
            file: directory.join(format!("{scope}.session")),
            entropy: format!("betterclip.account.v1|{ISSUER}|{CLIENT_ID}|{scope}").into_bytes(),
        }
    }

    #[cfg(windows)]
    fn transform(&self, bytes: &[u8], decrypt: bool) -> Result<zeroize::Zeroizing<Vec<u8>>> {
        let blob = crate::windows_dpapi::transform(bytes, &self.entropy, decrypt)
            .map_err(|_| Error::Storage)?;
        Ok(zeroize::Zeroizing::new(
            blob.bytes(LIMIT).map_err(|_| Error::Storage)?.to_vec(),
        ))
    }

    #[cfg(not(windows))]
    fn transform(&self, _: &[u8], _: bool) -> Result<zeroize::Zeroizing<Vec<u8>>> {
        Err(Error::Storage)
    }

    pub fn read(&self) -> Result<Option<Session>> {
        let file = match std::fs::File::open(&self.file) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            _ => return Err(Error::Storage),
        };
        let mut encrypted = Vec::new();
        file.take(LIMIT as u64 + 1)
            .read_to_end(&mut encrypted)
            .map_err(|_| Error::Storage)?;
        if encrypted.is_empty() || encrypted.len() > LIMIT {
            return Err(Error::Storage);
        }
        let bytes = self.transform(&encrypted, true)?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| Error::Storage)
    }

    pub fn write(&self, session: &Session) -> Result<()> {
        let bytes =
            zeroize::Zeroizing::new(serde_json::to_vec(session).map_err(|_| Error::Storage)?);
        let encrypted = self.transform(&bytes, false)?;
        let dir = self.file.parent().ok_or(Error::Storage)?;
        std::fs::create_dir_all(dir).map_err(|_| Error::Storage)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| Error::Storage)?;
        temp.write_all(&encrypted)
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|_| Error::Storage)?;
        temp.persist(&self.file).map_err(|_| Error::Storage)?;
        Ok(())
    }

    pub fn clear(&self) -> Result<()> {
        match std::fs::remove_file(&self.file) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(Error::Storage),
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn dpapi_does_not_expose_sessions_or_accept_another_root_or_modified_data() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = Vault::under(tmp.path(), Path::new("first"));
        let second = Vault::under(tmp.path(), Path::new("second"));
        assert!(vault.read().unwrap().is_none());
        let mut session = super::super::test_session();
        vault.write(&session).unwrap();
        session.refresh = "rotated-refresh".into();
        vault.write(&session).unwrap();
        assert_eq!(vault.read().unwrap().unwrap().refresh, "rotated-refresh");
        let mut bytes = std::fs::read(&vault.file).unwrap();
        assert!(!bytes
            .windows(7)
            .any(|part| part == b"rotated" || part == b"subject"));
        std::fs::write(&second.file, &bytes).unwrap();
        assert!(matches!(second.read(), Err(Error::Storage)));
        bytes[50] ^= 1;
        std::fs::write(&vault.file, bytes).unwrap();
        assert!(matches!(vault.read(), Err(Error::Storage)));
        vault.clear().unwrap();
        vault.clear().unwrap();
        assert!(vault.read().unwrap().is_none());
    }
}
