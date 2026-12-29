//! Finder uses AppKit's reopen callback. Direct executable launches can
//! request the same presentation over a private Unix-domain socket. The
//! library file lock alone decides ownership, including after a crash.
use cliphost_core::paths::AppPaths;
use std::{
    ffi::OsStr,
    fs::{self, File, TryLockError},
    io::{self, Read, Write},
    net::Shutdown,
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{FileTypeExt, MetadataExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{mpsc, oneshot},
    time::timeout,
};

unsafe extern "C" {
    fn geteuid() -> u32;
    fn ec_instance_temp_dir(buf: *mut u8, size: usize) -> usize;
    fn ec_instance_peer(fd: i32) -> bool;
    fn ec_instance_parent_is_host() -> bool;
}

const SHOW: &[u8] = b"show\n";
const ACK: u8 = 1;
const WAIT_FOR_UI: Duration = Duration::from_secs(10);

pub(crate) type Reopens = mpsc::Receiver<oneshot::Sender<()>>;
type Identity = (u64, u64);

fn identity(m: &fs::Metadata) -> Identity {
    (m.dev(), m.ino())
}

fn user_dir() -> Option<PathBuf> {
    let mut bytes = [0; 1024];
    let size = unsafe { ec_instance_temp_dir(bytes.as_mut_ptr(), bytes.len()) };
    if !(2..=bytes.len()).contains(&size) || bytes[size - 1] != 0 {
        return None;
    }
    Some(PathBuf::from(OsStr::from_bytes(&bytes[..size - 1])))
}

fn endpoint(dir: &Path, lock: &fs::Metadata) -> Option<PathBuf> {
    let owner = unsafe { geteuid() };
    let folder = dir.symlink_metadata().ok()?;
    if !dir.is_absolute()
        || !folder.is_dir()
        || folder.uid() != owner
        || folder.mode() & 0o022 != 0
        || !lock.is_file()
        || lock.uid() != owner
        || lock.nlink() != 1
    {
        return None;
    }
    // APFS aliases for the same lock must address the same server. Keep the
    // socket name short even when the chosen library has a very long path.
    let key = format!(
        "{}:{}:{}",
        super::PRODUCT_IDENTIFIER,
        lock.dev(),
        lock.ino()
    );
    let digest = blake3::hash(key.as_bytes()).to_hex();
    Some(dir.join(format!(".ec-{}.sock", &digest[..24])))
}

fn socket_identity(path: &Path) -> Option<Identity> {
    let m = path.symlink_metadata().ok()?;
    (m.file_type().is_socket() && m.uid() == unsafe { geteuid() }).then(|| identity(&m))
}

struct Published {
    path: PathBuf,
    id: Identity,
    // Keep the lock even if runtime shutdown briefly outlives the host.
    _claim: File,
}

impl Drop for Published {
    fn drop(&mut self) {
        if socket_identity(&self.path) == Some(self.id) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(crate) struct Server {
    listener: UnixListener,
    published: Published,
}

impl Server {
    fn bind(path: PathBuf, lock: &File) -> io::Result<Self> {
        // Only the exclusive library owner cleans a stale endpoint. Never
        // follow a link or delete a regular file in the user temp directory.
        if socket_identity(&path).is_some() {
            fs::remove_file(&path)?;
        }
        let claim = lock.try_clone()?;
        let listener = UnixListener::bind(&path)?;
        let id = socket_identity(&path).ok_or(io::ErrorKind::PermissionDenied)?;
        let published = Published {
            path,
            id,
            _claim: claim,
        };
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            published,
        })
    }

    pub(crate) async fn serve(self, requests: mpsc::Sender<oneshot::Sender<()>>) {
        let Self {
            listener,
            published: _published,
        } = self;
        let Ok(listener) = tokio::net::UnixListener::from_std(listener) else {
            return;
        };
        loop {
            let (mut peer, _) = match listener.accept().await {
                Ok(connection) => connection,
                Err(_) if requests.is_closed() => return,
                Err(_) => {
                    // Temporary descriptor pressure must not retire the
                    // endpoint for the rest of the process's lifetime.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            if !unsafe { ec_instance_peer(peer.as_raw_fd()) } {
                continue;
            }
            let read = async {
                let mut body = [0; SHOW.len()];
                peer.read_exact(&mut body).await?;
                Ok::<_, io::Error>(body.as_slice() == SHOW && peer.read(&mut [0]).await? == 0)
            };
            if !matches!(
                timeout(Duration::from_millis(500), read).await,
                Ok(Ok(true))
            ) {
                continue;
            }
            // No argv forwarding. The UI confirms the existing show command
            // after GPUI is ready, including a launch during initial startup.
            let (ack, shown) = oneshot::channel();
            if requests.try_send(ack).is_err() {
                if requests.is_closed() {
                    return;
                }
                continue;
            }
            if matches!(timeout(WAIT_FOR_UI, shown).await, Ok(Ok(()))) {
                let _ = timeout(Duration::from_millis(500), peer.write_all(&[ACK])).await;
            }
        }
    }
}

fn notify(path: &Path) -> io::Result<bool> {
    let id = socket_identity(path).ok_or(io::ErrorKind::NotFound)?;
    let mut peer = UnixStream::connect(path)?;
    if !unsafe { ec_instance_peer(peer.as_raw_fd()) } || socket_identity(path) != Some(id) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    peer.set_write_timeout(Some(Duration::from_millis(500)))?;
    peer.set_read_timeout(Some(WAIT_FOR_UI + Duration::from_secs(1)))?;
    peer.write_all(SHOW)?;
    peer.shutdown(Shutdown::Write)?;
    let mut ack = [0];
    Ok(peer.read_exact(&mut ack).is_ok() && ack == [ACK])
}

pub(crate) fn claim(
    paths: &AppPaths,
    interactive: bool,
    background: bool,
) -> Result<(File, Option<Server>), String> {
    // A direct child of this executable can be a restart even without the
    // Windows-specific predecessor argument. Never wake its exiting parent.
    let replacement = interactive && unsafe { ec_instance_parent_is_host() };
    let dir = interactive.then(user_dir).flatten();
    let (lock, server) = claim_in(paths, dir.as_deref(), background, replacement)?;
    if interactive && server.is_none() {
        // Failure to publish never relaxes the library lock or blocks Finder.
        eprintln!("Direct launch notification unavailable. Use Finder to reopen EaClip.");
    }
    Ok((lock, server))
}

fn claim_in(
    paths: &AppPaths,
    dir: Option<&Path>,
    background: bool,
    replacement: bool,
) -> Result<(File, Option<Server>), String> {
    let wait = if replacement {
        30
    } else if dir.is_some() && !background {
        3
    } else {
        0
    };
    let deadline = Instant::now() + Duration::from_secs(wait);
    let mut attempted = false;
    loop {
        match paths.claim_macos_library() {
            Ok(lock) => {
                let server = dir.and_then(|dir| {
                    let socket = endpoint(dir, &lock.metadata().ok()?)?;
                    Server::bind(socket, &lock).ok()
                });
                return Ok((lock, server));
            }
            Err(TryLockError::Error(e)) => {
                return Err(format!("Cannot lock EaClip data folder: {e}"))
            }
            Err(TryLockError::WouldBlock) => {}
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "{} EaClip is already using this library",
                super::EXISTING_INSTANCE_PREFIX
            ));
        }
        if !replacement && !attempted {
            let lock = paths.data_root.join(".eaclip.lock").symlink_metadata().ok();
            if let Some(path) = lock.and_then(|lock| endpoint(dir?, &lock)) {
                if let Ok(shown) = notify(&path) {
                    if shown {
                        return Err(format!(
                            "{} EaClip window requested",
                            super::EXISTING_INSTANCE_PREFIX
                        ));
                    }
                    attempted = true; // Ambiguous delivery: retry the lock, never the request.
                }
            }
        }
        // A primary can die between lock contention and connect. Only a
        // subsequent successful lock can promote this launch to owner.
        std::thread::sleep(Duration::from_millis(40));
    }
}

#[cfg(test)]
#[path = "macos_instance_tests.rs"]
mod tests;
