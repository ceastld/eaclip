use super::*;
use crate::{
    model::{ClipKind, ClipRecord, FavorRecord},
    paths::AppPaths,
};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};

fn identity(name: &str) -> Identity {
    Identity {
        subject: name.into(),
        display_name: name.into(),
        expires_at: u64::MAX,
    }
}

fn computer(root: &std::path::Path) -> (Job, watch::Sender<AccountState>) {
    crate::clipboard::force_headless(true);
    let host = HostState::open(AppPaths::from_data_root(root.to_path_buf()), 28965).unwrap();
    let id = identity("fixture");
    let scope = id.storage_key();
    let (account, tx) = Account::fixture(id);
    let sessions = account.subscribe();
    host.inner.lock().alinko = Some(account);
    assert_ne!(host.account_favorites_status()["enabled"], true);
    host.account_favorites_command("fixture", "enable").unwrap();
    let generation = host.account_favorites.state.lock().generation;
    (
        Job {
            host,
            scope,
            generation,
            sessions,
        },
        tx,
    )
}

#[test]
fn consent_is_pinned_to_the_local_collection_and_rechecked_after_pause_or_logout() {
    let root = tempfile::tempdir().unwrap();
    let (job, tx) = computer(root.path());
    let host = &job.host;
    assert_eq!(host.account_favorites_status()["enabled"], true);
    assert!(job.check().is_ok());
    host.account_favorites_command("fixture", "disable")
        .unwrap();
    assert!(job.check().is_err());
    host.account_favorites_command("fixture", "enable").unwrap();
    assert!(job.check().is_err());
    tx.send_replace(AccountState::SignedOut(None));
    assert!(host.account_favorites_command("fixture", "sync").is_err());
    tx.send_replace(AccountState::SignedIn(identity("other")));
    assert_eq!(host.account_favorites_status()["boundToOther"], true);
    assert!(host.account_favorites_command("other", "enable").is_err());
    assert!(host.account_favorites_command("fixture", "enable").is_err());
    let stored = load_preference(&host.store().lock()).unwrap().unwrap();
    assert_eq!(stored.scope, job.scope);
}

#[test]
fn editor_opens_the_public_favorites_page_without_a_desktop_session() {
    let root = tempfile::tempdir().unwrap();
    let (job, tx) = computer(root.path());
    let host = &job.host;
    tx.send_replace(AccountState::SignedOut(None));
    host.set_shell_open_runner(|url| {
        assert_eq!(url, "https://alinko.cc/favorites");
        Ok(())
    });
    host.open_account_favorites_editor().unwrap();
    assert!(host.account_favorites.http.get().is_none());

    host.set_shell_open_runner(|_| Err("browser launch failed".into()));
    assert_eq!(
        host.open_account_favorites_editor().unwrap_err(),
        "browser launch failed"
    );
}

pub(in crate::host) struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn node() -> Command {
    let mut cmd = Command::new("node");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let dir = std::env::var_os("ALINKO_FAVORITES_DIR")
        .expect("Set ALINKO_FAVORITES_DIR to the Alinko services/favorites checkout");
    cmd.current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    cmd
}

pub(in crate::host) fn service_fixture() -> (Server, u16, reqwest::header::HeaderValue) {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut server = Server(
        node()
            .arg("fixture.mjs")
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(server.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let fixture: Value = serde_json::from_str(&line).unwrap();
    (
        server,
        fixture["port"].as_u64().unwrap() as u16,
        reqwest::header::HeaderValue::from_str(fixture["token"].as_str().unwrap()).unwrap(),
    )
}

async fn service() -> (Server, Client) {
    let (server, port, token) = service_fixture();
    let client = Client::loopback(port, token).await.unwrap();
    (server, client)
}

#[tokio::test]
#[ignore = "requires Node.js 22 and ALINKO_FAVORITES_DIR"]
async fn eaclip_login_device_uses_only_the_access_token_without_enabling_favorites() {
    let (_server, port, token) = service_fixture();
    let local = tempfile::tempdir().unwrap();
    for _ in 0..2 {
        crate::alinko::login_device::loopback(
            port,
            token.clone(),
            local.path(),
            &identity("fixture"),
        )
        .await
        .unwrap();
    }
}

#[tokio::test]
#[ignore = "requires Node.js 22 and ALINKO_FAVORITES_DIR"]
async fn account_favorites_node_stream_wakes_after_commit() {
    let (_server, port, token) = service_fixture();
    let mut client = Client::loopback(port, token.clone()).await.unwrap();
    let (updates, mut notifications) = watch::channel(false);
    let stream = tokio::spawn(async move {
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        events::receive_from(&http, &format!("http://127.0.0.1:{port}"), token, &updates).await
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        notifications.changed().await.unwrap();
        assert!(*notifications.borrow_and_update());
        let result = client.commit(&Commit {
            request_id: uuid::Uuid::new_v4().simple().to_string(),
            base_version: 0,
            upserts: BTreeMap::new(),
            removes: Vec::new(),
            roots: Vec::new(),
        }).await.unwrap();
        assert!(matches!(result, Published::Accepted(1)));
        notifications.changed().await.unwrap();
        assert!(*notifications.borrow_and_update());
        assert_eq!(client.version().await.unwrap(), 1);
    }).await.expect("the stream should wake without waiting for a polling interval");
    stream.abort();
    let _ = stream.await;
}

#[test]
#[ignore = "requires Node.js 22 and ALINKO_FAVORITES_DIR"]
fn account_favorites_node_web_edit_round_trip() {
    let limits = Limits::account();
    for document in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_root(root.path().join("favorites"));
        paths.ensure().unwrap();
        if document {
            rusqlite::Connection::open(&paths.db)
                .unwrap()
                .execute_batch(
                    "CREATE TABLE clip_item(Id TEXT PRIMARY KEY,Data TEXT);
                 CREATE TABLE favor_item(Id TEXT PRIMARY KEY,Data TEXT,RowToken TEXT);",
                )
                .unwrap();
        }
        let db = AppStore::open(&paths.db).unwrap();
        let mut text = FavorRecord::from_clip(&ClipRecord::new_text("甲\r\n乙", "test"), None);
        text.id = "reply".into();
        let mut file = FavorRecord::from_clip(&ClipRecord::new_text("", "test"), None);
        file.id = "file".into();
        file.kind = ClipKind::FileClipItem;
        file.file_paths = vec![r"C:\old.txt".into()];
        let mut action = text.clone();
        action.id = "action".into();
        action.kind = ClipKind::ActionClipItem;
        action.body_text = Some(r#"{"Id":"example","Title":"示例动作"}"#.into());
        action.execute_param = "before".into();
        let mut steps = text.clone();
        steps.id = "steps".into();
        steps.kind = ClipKind::StepClipItem;
        steps.body_text = Some(r#"{"Steps":[]}"#.into());
        let mut command = text.clone();
        command.id = "command".into();
        command.kind = ClipKind::CmdClipItem;
        command.body_text = Some("before".into());
        db.replace_favors(&[text, file, action, steps, command])
            .unwrap();
        let before = portable::export_favorites(&db, &paths, &limits).unwrap();
        let mut browser = node().args(["--input-type=module", "--eval", r#"
            import { readFileSync } from 'node:fs'
            import { edit } from './web/model.mjs'
            import { planOperation, applyOperation } from './web/operations.mjs'
            const entries = JSON.parse(readFileSync(0, 'utf8'))
            entries['favor/reply'] = edit(entries['favor/reply'], { title: '网页标题', text: '甲\n新内容' })
            entries['favor/file'] = edit(entries['favor/file'], { paths: ['D:\\new.txt'] })
            entries['favor/action'] = edit(entries['favor/action'], { executeParam: '参数\n第二行' })
            entries['favor/command'] = edit(entries['favor/command'], { command: 'after' })
            entries['favor/steps'] = edit(entries['favor/steps'], { stepData: '{"Steps":[{}]}' })
            let snapshot = { entries, roots: [] }
            const parentId = 'a'.repeat(32)
            for (const operation of [
              {type:'create', kind:'folder', id:parentId, parentId:null, title:'网页新建', content:''},
              {type:'move', id:'action', parentId},
              {type:'create', kind:'link', id:'b'.repeat(32), parentId, title:'链接', content:'https://example.org/'},
              {type:'duplicate', id:'steps', newId:'c'.repeat(32), parentId},
              {type:'delete', id:'c'.repeat(32)}
            ]) {
              snapshot = applyOperation(snapshot, planOperation(snapshot, operation, new Date().toISOString()), 1)
            }
            process.stdout.write(JSON.stringify(snapshot))
        "#]).spawn().unwrap();
        serde_json::to_writer(browser.stdin.take().unwrap(), &before.entries).unwrap();
        let output = browser.wait_with_output().unwrap();
        assert!(output.status.success());
        let snapshot: Snapshot = serde_json::from_slice(&output.stdout).unwrap();
        let plan = ApplyPlan {
            expected_revision: before.revision,
            entries: snapshot.entries,
            roots: snapshot.roots,
            blobs: before.blobs,
            receipt: None,
        };
        portable::apply_favorites(&db, &paths, &plan, &limits).unwrap();
        drop(db);
        let db = AppStore::open(&paths.db).unwrap();
        let reply = db.get_favor("reply").unwrap();
        assert_eq!(reply.name, "网页标题");
        assert_eq!(reply.body_text.as_deref(), Some("甲\r\n新内容"));
        assert_eq!(db.get_favor("file").unwrap().file_paths, [r"D:\new.txt"]);
        let action = db.get_favor("action").unwrap();
        assert_eq!(action.execute_param, "参数\n第二行");
        assert!(action.summary().contains("示例动作"));
        assert_eq!(action.parent_id.as_ref(), plan.roots.first());
        assert_eq!(
            db.get_favor(&plan.roots[0]).unwrap().children,
            ["action".to_string(), "b".repeat(32)]
        );
        assert_eq!(
            db.get_favor("steps").unwrap().body_text.as_deref(),
            Some(r#"{"Steps":[{}]}"#)
        );
        assert_eq!(
            db.get_favor("command").unwrap().body_text.as_deref(),
            Some("after")
        );
        let after = portable::export_favorites(&db, &paths, &limits).unwrap();
        assert_eq!(after.roots, plan.roots);
        assert_eq!(after.entries, plan.entries);
        assert!(after.blobs.is_empty() && after.issues.is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires Node.js 22 with node:sqlite and ALINKO_FAVORITES_DIR"]
async fn account_favorites_node_round_trip() {
    let (_server, mut client) = service().await;
    let root = tempfile::tempdir().unwrap();
    let (a, _a_session) = computer(&root.path().join("a"));
    let (b, _b_session) = computer(&root.path().join("b"));
    let home = a.host.favor_folder_create(&json!({"name":"常用"})).unwrap();
    let folder = a
        .host
        .favor_folder_create(&json!({"name":"示例目录","parentId":home["id"]}))
        .unwrap()["id"]
        .clone();
    let reply = a
        .host
        .save_text_favorite(
            folder.as_str().unwrap(),
            "回复",
            "今天发出。\r\n稍后补单号。",
        )
        .unwrap()["createdIds"][0]
        .clone();
    let paths = a.host.inner.lock().paths.clone();
    let source = paths.image_library.join("sample.png");
    image::RgbaImage::new(2, 3).save(&source).unwrap();
    let mut image = FavorRecord::from_clip(&ClipRecord::new_text("", "test"), None);
    image.kind = ClipKind::ImageClipItem;
    image.image_path = Some(source.to_string_lossy().into_owned());
    a.host.store().lock().insert_favor(&image).unwrap();
    b.host
        .save_text_favorite("", "第二台", "仅在第二台创建")
        .unwrap();

    assert_eq!(a.sync(&mut client).await.unwrap(), (1, 4));
    assert_eq!(b.sync(&mut client).await.unwrap(), (2, 5));
    assert_eq!(a.sync(&mut client).await.unwrap(), (2, 5));
    assert_eq!(b.sync(&mut client).await.unwrap(), (2, 5));
    let restored = b
        .host
        .store()
        .lock()
        .get_favor(&image.id)
        .unwrap()
        .image_path
        .unwrap();
    assert!(std::path::Path::new(&restored).starts_with(b.host.data_root()));
    let expected = std::fs::read(&source).unwrap();
    assert_eq!(std::fs::read(&restored).unwrap(), expected);
    let (bytes, mime) = b.host.favor_image_bytes(&image.id).unwrap();
    assert_eq!(bytes, expected);
    assert_eq!(mime, "image/png");
    assert_eq!(
        b.host.hover_image_file(&image.id, true).unwrap(),
        std::path::Path::new(&restored)
    );
    let record = b
        .host
        .store()
        .lock()
        .get_favor(reply.as_str().unwrap())
        .unwrap();
    assert_eq!(
        record.body_text.as_deref(),
        Some("今天发出。\r\n稍后补单号。")
    );
    assert_eq!(record.parent_id.as_deref(), folder.as_str());

    // A request reaches the server but its response is lost. On the next
    // attempt a newer local edit must survive replay of that exact request.
    let base = client.read().await.unwrap();
    let mut edited = base.clone();
    let key = format!("favor/{}", reply.as_str().unwrap());
    edited.entries.get_mut(&key).unwrap()["record"]["name"] = json!("新标题");
    let pending = Commit::between(&base, &edited).unwrap();
    assert_eq!(pending.upserts.len(), 1);
    let mut row = record;
    row.name = "新标题".into();
    b.host.store().lock().save_favor(&row).unwrap();
    let replica = Replica {
        scope: b.scope.clone(),
        base,
        pending: Some(pending),
    };
    b.save(serde_json::to_string(&replica).unwrap())
        .await
        .unwrap();
    assert!(matches!(
        client
            .commit(replica.pending.as_ref().unwrap())
            .await
            .unwrap(),
        Published::Accepted(3)
    ));
    b.host.save_text_favorite("", "途中新增", "保留").unwrap();
    assert_eq!(b.sync(&mut client).await.unwrap(), (4, 6));
    assert_eq!(a.sync(&mut client).await.unwrap(), (4, 6));
    assert_eq!(
        a.host.store().lock().get_favor(&row.id).unwrap().name,
        "新标题"
    );

    a.host.favor_delete(&json!({"id":folder})).unwrap();
    assert_eq!(a.sync(&mut client).await.unwrap(), (5, 4));
    assert_eq!(b.sync(&mut client).await.unwrap(), (5, 4));
    assert!(b.host.store().lock().get_favor(&row.id).is_err());
    let (c, _c_session) = computer(&root.path().join("c"));
    assert_eq!(c.sync(&mut client).await.unwrap(), (5, 4));
    assert_eq!(c.host.store().lock().list_favors().unwrap().len(), 4);
}
