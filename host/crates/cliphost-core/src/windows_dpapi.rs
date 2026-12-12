//! Current-user protection shared by archives and account sessions.
//! Each caller supplies its own domain-specific additional entropy.
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{LocalFree, HLOCAL},
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    },
};

pub(super) struct LocalBlob {
    blob: CRYPT_INTEGER_BLOB,
    plaintext: bool,
}

impl LocalBlob {
    pub(super) fn bytes(&self, maximum: usize) -> Result<&[u8], String> {
        let length = self.blob.cbData as usize;
        if length > maximum {
            return Err("DPAPI 输出超过归档大小限制。".into());
        }
        if length == 0 {
            return Ok(&[]);
        }
        if self.blob.pbData.is_null() {
            return Err("DPAPI 返回了无效缓冲区。".into());
        }
        // The successful DPAPI call owns this LocalAlloc buffer for exactly
        // cbData bytes. The borrow cannot outlive the RAII owner below.
        Ok(unsafe { std::slice::from_raw_parts(self.blob.pbData, length) })
    }
}

impl Drop for LocalBlob {
    fn drop(&mut self) {
        if self.blob.pbData.is_null() {
            return;
        }
        unsafe {
            if self.plaintext {
                // Use volatile writes: ordinary memset/write_bytes can be
                // removed once the allocation is about to be released.
                for offset in 0..self.blob.cbData as usize {
                    std::ptr::write_volatile(self.blob.pbData.add(offset), 0);
                }
            }
            let _ = LocalFree(HLOCAL(self.blob.pbData.cast()));
        }
        self.blob.pbData = std::ptr::null_mut();
        self.blob.cbData = 0;
    }
}

pub(super) fn transform(bytes: &[u8], entropy: &[u8], decrypt: bool) -> Result<LocalBlob, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(|_| "DPAPI 输入长度超过 DWORD 范围。")?,
        // DPAPI's legacy DATA_BLOB is not const-correct; neither function
        // mutates its input bytes. Empty input is represented by cbData=0.
        pbData: bytes.as_ptr().cast_mut(),
    };
    let additional = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(entropy.len()).map_err(|_| "DPAPI 上下文长度无效。")?,
        pbData: entropy.as_ptr().cast_mut(),
    };
    let mut output = LocalBlob {
        blob: CRYPT_INTEGER_BLOB::default(),
        plaintext: decrypt,
    };
    let result = unsafe {
        if decrypt {
            CryptUnprotectData(
                &input,
                None,
                Some(&additional as *const CRYPT_INTEGER_BLOB),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.blob,
            )
        } else {
            // No CRYPTPROTECT_LOCAL_MACHINE flag: protection stays bound to
            // the current user's Windows DPAPI context; no UI is permitted.
            CryptProtectData(
                &input,
                PCWSTR::null(),
                Some(&additional as *const CRYPT_INTEGER_BLOB),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.blob,
            )
        }
    };
    result.map_err(|error| {
        format!(
            "Windows DPAPI {}失败：{error}",
            if decrypt { "解密" } else { "保护" }
        )
    })?;
    Ok(output)
}
