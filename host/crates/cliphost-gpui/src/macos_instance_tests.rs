//! No UI, real library, user clipboard or network listener. The subprocess
//! runs only this test and uses its parent's fresh fixture directory.
use super::*;
use std::process::{Child, Command};

fn temporary() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::Builder::new()
        .prefix("ecprobe")
        .tempdir()
        .unwrap();
    fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700)).unwrap();
    temp
}

fn paths(dir: &Path, name: &str) -> AppPaths {
    let root = dir.join(name);
    fs::create_dir_all(&root).unwrap();
    AppPaths::from_data_root(root)
}

#[test]
fn macos_instance_isolation_and_socket_cleanup_do_not_touch_replacements() {
    let temp = temporary();
    let data = paths(temp.path(), "library");
    let other = paths(temp.path(), "different");
    let (lock, server) = claim(&data, false, false, &Launch::Clipboard).unwrap();
    assert!(server.is_none());
    let socket = endpoint(temp.path(), &lock.metadata().unwrap()).unwrap();
    assert!(!socket.exists());
    let (other_lock, other_server) =
        claim_in(&other, Some(temp.path()), false, false, &Launch::Clipboard).unwrap();
    let other_path = endpoint(temp.path(), &other_lock.metadata().unwrap()).unwrap();
    assert_ne!(socket, other_path);
    assert!(other_server.is_some() && other_path.exists());
    drop(other_server);
    assert!(!other_path.exists());
    assert!(!socket.exists());

    let server = Server::bind(socket.clone(), &lock).unwrap();
    fs::remove_file(&socket).unwrap();
    let target = temp.path().join("untouched");
    fs::write(&target, b"keep").unwrap();
    std::os::unix::fs::symlink(&target, &socket).unwrap();
    drop(server);
    assert!(Server::bind(socket.clone(), &lock).is_err());
    assert!(socket.is_symlink());
    assert_eq!(fs::read(target).unwrap(), b"keep");
}

const CHILD_ROOT: &str = "EACLIP_MAC_INSTANCE_TEST_CHILD_ROOT";

fn draft() -> Launch {
    Launch::parse_text(
        &[
            "collect",
            "text",
            "-d",
            " 订单 A \\\"原文\"\r\n第二行 | 🧭 ",
            "-t",
            "--workspace",
        ]
        .map(str::to_owned),
    )
    .unwrap()
}

fn searches() -> [Launch; 4] {
    [
        Launch::parse_command(&["verb", "--", "search", "clip"].map(str::to_owned)).unwrap(),
        Launch::parse_command(&["search", "favor"].map(str::to_owned)).unwrap(),
        Launch::parse_command(&["search-toggle".into()]).unwrap(),
        Launch::parse_command(&["search", "hide"].map(str::to_owned)).unwrap(),
    ]
}

fn background_host(dir: &Path) {
    assert!(unsafe { ec_instance_parent_is_host() });
    assert!(is_replacement(&Launch::Clipboard, true));
    assert!(!is_replacement(&draft(), true));
    assert!(searches().iter().all(|request| !is_replacement(request, true)));
    assert_eq!(dir.parent(), Some(std::env::temp_dir().as_path()));
    assert!(dir.file_name().unwrap().as_bytes().starts_with(b"ecprobe"));
    let data = paths(dir, "library");
    let (_lock, server) = claim_in(&data, Some(dir), true, false, &Launch::Clipboard).unwrap();
    let server = server.unwrap();
    let (send, mut requests) = mpsc::channel(1);
    fs::write(dir.join("ready"), b"").unwrap();
    // The client may connect before the UI has begun receiving requests.
    std::thread::sleep(Duration::from_millis(80));
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async move {
            let _worker = tokio::spawn(server.serve(send));
            let (request, ack) = timeout(Duration::from_secs(15), requests.recv())
                .await
                .unwrap()
                .unwrap();
            assert!(request == Launch::Clipboard);
            fs::write(dir.join("shown"), b"once").unwrap();
            ack.send(()).unwrap();
            for expected in [
                draft(),
                #[cfg(feature = "fusion")]
                Launch::Workspace,
            ]
            .into_iter()
            .chain(searches())
            {
                let (request, ack) = timeout(Duration::from_secs(10), requests.recv())
                    .await
                    .unwrap()
                    .unwrap();
                assert!(request == expected);
                ack.send(()).unwrap();
            }
            // A busy UI drops its receipt. The sender cannot claim success
            // or resend the draft just because it lost that receipt.
            let (request, ack) = timeout(Duration::from_secs(10), requests.recv())
                .await
                .unwrap()
                .unwrap();
            assert!(request == draft());
            drop(ack);
            // The parent kills this host without allowing destructor cleanup.
            assert!(timeout(Duration::from_secs(10), requests.recv())
                .await
                .is_err());
        });
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn macos_instance_secondary_reopens_same_host_then_recovers_a_crashed_owner() {
    if let Some(dir) = std::env::var_os(CHILD_ROOT) {
        return background_host(Path::new(&dir));
    }
    let temp = temporary();
    let dir = temp.path();
    let data = paths(dir, "library");
    let mut child = Running(
        Command::new(std::env::current_exe().unwrap())
            .arg("macos_instance_secondary_reopens_same_host_then_recovers_a_crashed_owner")
            .env(CHILD_ROOT, dir)
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while !dir.join("ready").exists() {
        assert!(child.0.try_wait().unwrap().is_none() && Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    let socket = endpoint(
        dir,
        &data.data_root.join(".eaclip.lock").metadata().unwrap(),
    )
    .unwrap();
    assert!(matches!(
        data.claim_macos_library(),
        Err(TryLockError::WouldBlock)
    ));
    assert!(claim_in(&data, Some(dir), true, false, &Launch::Clipboard).is_err());
    assert!(claim(&data, false, false, &Launch::Clipboard).is_err());
    assert!(claim(&data, false, false, &draft()).is_err());
    for search in searches() {
        assert!(claim(&data, false, false, &search).is_err());
        assert!(claim(&data, true, true, &search).is_err());
    }
    for invalid in [
        b"exit\n".as_slice(),
        b"show\n!",
        b"work\n!",
        b"find-clip\nshow\n",
        b"search favor",
        b"text\n",
        b"collect text hi",
    ] {
        let mut connection = UnixStream::connect(&socket).unwrap();
        connection
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        connection.write_all(invalid).unwrap();
        connection.shutdown(Shutdown::Write).unwrap();
        assert!(connection.read_exact(&mut [0]).is_err());
    }
    assert!(!dir.join("shown").exists());
    let error = claim_in(&data, Some(dir), false, false, &Launch::Clipboard)
        .err()
        .unwrap();
    assert!(crate::instance::is_existing_instance(&error) && error.contains("window requested"));
    assert_eq!(fs::read(dir.join("shown")).unwrap(), b"once");
    for launch in [
        draft(),
        #[cfg(feature = "fusion")]
        Launch::Workspace,
    ]
    .into_iter()
    .chain(searches())
    {
        let error = claim_in(&data, Some(dir), false, false, &launch)
            .err()
            .unwrap();
        assert!(crate::instance::is_existing_instance(&error));
        assert!(!error.contains("订单"));
    }
    let error = claim_in(&data, Some(dir), false, false, &draft())
        .err()
        .unwrap();
    assert!(!crate::instance::is_existing_instance(&error));
    assert!(!error.contains("订单"));

    let kill = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        drop(child);
    });
    // A replacement waits for the real lock, rather than accepting an ACK
    // from the outgoing owner or trusting a stale socket as an owner.
    let (lock, resumed) = claim_in(&data, Some(dir), false, true, &Launch::Clipboard).unwrap();
    kill.join().unwrap();
    assert!(resumed.is_some() && socket.exists());
    drop(resumed);
    drop(lock);
    assert!(!socket.exists());
    assert!(data.claim_macos_library().is_ok());
}
