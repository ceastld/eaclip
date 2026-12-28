//! Only an installed Quicker process in this user's session may receive actions.
//! No client-supplied names, filesystem probes or protocol launches during admission.
use std::{mem::size_of, os::windows::io::AsRawHandle, path::Path};
use tokio::net::windows::named_pipe::NamedPipeServer;
use windows::{
    core::{w, Owned, PCWSTR, PWSTR},
    Win32::{
        Foundation::{ERROR_SUCCESS, HANDLE},
        Security::{
            EqualSid, GetTokenInformation, TokenSessionId, TokenUser, SECURITY_MAX_SID_SIZE,
            TOKEN_QUERY, TOKEN_USER,
        },
        System::{
            Pipes::{GetNamedPipeClientProcessId, GetNamedPipeClientSessionId},
            Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_NOEXPAND, RRF_RT_REG_SZ},
            Threading::{
                GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
                PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
    },
};

pub(super) fn is_quicker_client(pipe: &NamedPipeServer) -> bool {
    check_client(HANDLE(pipe.as_raw_handle())).unwrap_or(false)
}

fn check_client(pipe: HANDLE) -> Option<bool> {
    let mut pid = 0;
    let mut session = 0;
    unsafe {
        GetNamedPipeClientProcessId(pipe, &mut pid).ok()?;
        GetNamedPipeClientSessionId(pipe, &mut session).ok()?;
        let process = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut path = vec![0u16; 32_768];
        let mut len = path.len() as u32;
        QueryFullProcessImageNameW(
            *process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )
        .ok()?;
        let image = String::from_utf16(&path[..len as usize]).ok()?;
        let expected = installer_command(&image)?;
        if !registered_command()?.eq_ignore_ascii_case(&expected) {
            return Some(false);
        }
        let mut host = User::new();
        let mut client = User::new();
        if host.read(GetCurrentProcess())? != session || client.read(*process)? != session {
            return Some(false);
        }
        Some(EqualSid(host.info.User.Sid, client.info.User.Sid).is_ok())
    }
}

// Both MSI versions register QuickerStarter.exe beside Quicker.exe. Read the
// machine registration directly so a per-user URL override cannot grant access.
fn installer_command(image: &str) -> Option<String> {
    let (dir, name) = image.rsplit_once('\\')?;
    if !Path::new(image).is_absolute()
        || image.starts_with('\\')
        || !name.eq_ignore_ascii_case("Quicker.exe")
    {
        return None;
    }
    Some(format!(r#""{dir}\QuickerStarter.exe" "%1""#))
}

fn registered_command() -> Option<String> {
    let mut buffer = vec![0u16; 32_768];
    let mut bytes = (buffer.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Classes\quicker\shell\open\command"),
            PCWSTR::null(),
            RRF_RT_REG_SZ | RRF_NOEXPAND,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if status != ERROR_SUCCESS || bytes < 4 || !bytes.is_multiple_of(2) {
        return None;
    }
    String::from_utf16(&buffer[..bytes as usize / 2 - 1]).ok()
}

// TokenUser writes a pointer into its own trailing storage. Fill each buffer
// in place and keep both alive and stationary through EqualSid.
#[repr(C)]
struct User {
    info: TOKEN_USER,
    sid: [u8; SECURITY_MAX_SID_SIZE as usize],
}

impl User {
    fn new() -> Self {
        Self {
            info: TOKEN_USER::default(),
            sid: [0; SECURITY_MAX_SID_SIZE as usize],
        }
    }

    unsafe fn read(&mut self, process: HANDLE) -> Option<u32> {
        let mut token = Owned::<HANDLE>::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut *token).ok()?;
        let mut len = 0;
        let mut session = 0u32;
        GetTokenInformation(
            *token,
            TokenSessionId,
            Some((&raw mut session).cast()),
            size_of::<u32>() as u32,
            &mut len,
        )
        .ok()?;
        GetTokenInformation(
            *token,
            TokenUser,
            Some((self as *mut Self).cast()),
            size_of::<Self>() as u32,
            &mut len,
        )
        .ok()?;
        Some(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_registered_sibling_of_the_actual_client_matches() {
        let expected = installer_command(r"D:\Program Files\工具\QUICKER.exe").unwrap();
        assert!(expected.eq_ignore_ascii_case(r#""d:\Program Files\工具\QuickerStarter.exe" "%1""#));
        assert!(!expected.eq_ignore_ascii_case(r#""D:\Other\QuickerStarter.exe" "%1""#));
        for image in [
            r"Quicker.exe",
            r"\\server\share\Quicker.exe",
            r"C:\QuickerStarter.exe",
            r"C:\FakeQuicker.exe",
        ] {
            assert!(installer_command(image).is_none());
        }
    }

    #[test]
    fn process_token_matches_itself() {
        let (mut a, mut b) = (User::new(), User::new());
        unsafe {
            let session = a.read(GetCurrentProcess()).unwrap();
            assert_eq!(b.read(GetCurrentProcess()), Some(session));
            assert!(EqualSid(a.info.User.Sid, b.info.User.Sid).is_ok());
        }
    }

    #[tokio::test]
    async fn disconnected_pipe_and_ordinary_client_are_rejected() {
        use tokio::net::windows::named_pipe::{ClientOptions, ServerOptions};
        let name = format!(r"\\.\pipe\eaclip-peer-test-{}", uuid::Uuid::new_v4());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)
            .unwrap();
        assert!(!is_quicker_client(&server));
        let _client = ClientOptions::new().open(&name).unwrap();
        server.connect().await.unwrap();
        assert!(!is_quicker_client(&server));
    }
}
