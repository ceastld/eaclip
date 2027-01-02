use crate::{
    favorite_image,
    options::{Action, Options},
    Failure,
};
use serde_json::{json, Value};
use std::{
    fs, io,
    os::windows::{ffi::OsStrExt, fs::MetadataExt, io::AsRawHandle},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY},
    System::{
        Pipes::GetNamedPipeServerProcessId,
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{
            CreateProcessW, OpenProcess, QueryFullProcessImageNameW, CREATE_NO_WINDOW,
            PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
        },
    },
    UI::WindowsAndMessaging::{AllowSetForegroundWindow, GetForegroundWindow},
};

// Existing product endpoint and framing. No Quicker process is required.
const PIPE: &str = r"\\.\pipe\IntelliTools_ClipHost_Tauri_PipeRpc_ITCP2026";
const MAX_FRAME: usize = 1024 * 1024;

fn local(message: impl ToString) -> Failure {
    Failure::new("local_error", message, 6)
}
fn transport(error: io::Error) -> Failure {
    Failure::new("transport_error", error, 6)
}

pub(super) fn plain_file(path: &Path) -> bool {
    // Inspect ancestors before the file itself; never hydrate cloud placeholders.
    if path.components().any(|part| {
        let name = part.as_os_str().to_string_lossy().to_lowercase();
        name.starts_with("onedrive") || name == "dropbox" || name.starts_with("icloud")
    }) {
        return false;
    }
    for parent in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let Ok(metadata) = fs::symlink_metadata(parent) else {
            return false;
        };
        if metadata.file_attributes() & 0x441400 != 0 {
            return false;
        }
    }
    path.is_file()
}

fn executable(path: &Path) -> Result<PathBuf, Failure> {
    let full = std::path::absolute(path).map_err(local)?;
    if !plain_file(&full) {
        return Err(local(format!(
            "Host executable is missing, linked or offline: {}",
            path.display()
        )));
    }
    fs::canonicalize(full).map_err(local)
}

struct HostTarget {
    image: PathBuf,
    data_root: Option<PathBuf>,
}

fn append_argument(line: &mut Vec<u16>, value: &std::ffi::OsStr) {
    crate::command_line::append_quoted(line, value.encode_wide());
}

fn launch(host: &HostTarget, script_test: bool) -> Result<(), Failure> {
    let image: Vec<_> = host.image.as_os_str().encode_wide().chain([0]).collect();
    let directory: Vec<_> = host
        .image
        .parent()
        .unwrap()
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    let mut line = Vec::new();
    append_argument(&mut line, host.image.as_os_str());
    append_argument(&mut line, std::ffi::OsStr::new("--background"));
    if let Some(root) = &host.data_root {
        append_argument(&mut line, std::ffi::OsStr::new("--data-root"));
        append_argument(&mut line, root.as_os_str());
    }
    if script_test {
        append_argument(&mut line, std::ffi::OsStr::new("--script-test-instance"));
        append_argument(&mut line, std::ffi::OsStr::new("--api-port"));
        append_argument(&mut line, std::ffi::OsStr::new("0"));
    }
    if line.contains(&0) {
        return Err(local("Host arguments cannot contain NUL."));
    }
    line.push(0);
    unsafe {
        let startup = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            ..std::mem::zeroed()
        };
        let mut process: PROCESS_INFORMATION = std::mem::zeroed();
        // bInheritHandles=false is essential: a background host must not keep
        // the calling program's captured stdout/stderr pipes alive after CLI exit.
        if CreateProcessW(
            image.as_ptr(),
            line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            CREATE_NO_WINDOW,
            std::ptr::null(),
            directory.as_ptr(),
            &startup,
            &mut process,
        ) == 0
        {
            return Err(transport(io::Error::last_os_error()));
        }
        CloseHandle(process.hThread);
        CloseHandle(process.hProcess);
    }
    Ok(())
}

fn hosts(explicit: Option<&Path>) -> Result<Vec<HostTarget>, Failure> {
    if let Some(path) = explicit {
        return executable(path).map(|image| {
            vec![HostTarget {
                image,
                data_root: None,
            }]
        });
    }
    let mut paths = Vec::new();
    let installed = std::env::var_os("LOCALAPPDATA").into_iter().flat_map(|base| {
        let programs = PathBuf::from(base).join("Programs");
        [programs.join("EaClip"), programs.join("ClipHostRust")]
    }).collect::<Vec<_>>();
    for root in &installed {
        let record = root.join("dev-host.json");
        if plain_file(&record) {
            let metadata = fs::metadata(&record).map_err(local)?;
            if metadata.len() > 64 * 1024 {
                return Err(local("Development host registration is too large."));
            }
            let data: Value =
                serde_json::from_slice(&fs::read(&record).map_err(local)?).map_err(local)?;
            if data["schemaVersion"] != 1 || data["profile"] != "debug" || data["apiPort"] != 28965
            {
                return Err(local("Unsupported development host registration."));
            }
            if let Some(path) = data["executable"].as_str().map(PathBuf::from) {
                if path.is_absolute()
                    && path
                        .file_name()
                        .is_some_and(|name| name.eq_ignore_ascii_case("cliphost-gpui.exe"))
                {
                    let data_root = data["dataRoot"].as_str().map(PathBuf::from);
                    if data_root.as_ref().is_some_and(|root| !root.is_absolute()) {
                        return Err(local("Development data root must be absolute."));
                    }
                    paths.push(HostTarget {
                        image: path,
                        data_root,
                    });
                    break;
                }
            }
        }
    }
    if let Some(parent) = std::env::current_exe().map_err(local)?.parent() {
        paths.push(HostTarget {
            image: parent.join("cliphost-app.exe"),
            data_root: None,
        });
        paths.push(HostTarget {
            image: parent.join("cliphost-gpui.exe"),
            data_root: None,
        });
    }
    for root in installed {
        paths.push(HostTarget {
            image: root.join("cliphost-app.exe"),
            data_root: None,
        });
    }
    Ok(paths
        .into_iter()
        .filter_map(|target| {
            executable(&target.image)
                .ok()
                .map(|image| HostTarget { image, ..target })
        })
        .collect())
}

fn peer(stream: &NamedPipeClient, allowed: &[HostTarget]) -> Result<(u32, PathBuf), Failure> {
    unsafe {
        let mut pid = 0;
        if GetNamedPipeServerProcessId(stream.as_raw_handle(), &mut pid) == 0 {
            return Err(transport(io::Error::last_os_error()));
        }
        let (mut ours, mut theirs) = (0, 0);
        if ProcessIdToSessionId(std::process::id(), &mut ours) == 0
            || ProcessIdToSessionId(pid, &mut theirs) == 0
            || ours != theirs
        {
            return Err(local("The pipe server is not in this Windows session."));
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Err(transport(io::Error::last_os_error()));
        }
        let mut image = vec![0u16; 32768];
        let mut size = image.len() as u32;
        let success = QueryFullProcessImageNameW(process, 0, image.as_mut_ptr(), &mut size);
        let error = io::Error::last_os_error();
        CloseHandle(process);
        if success == 0 {
            return Err(transport(error));
        }
        let path = PathBuf::from(String::from_utf16_lossy(&image[..size as usize]));
        let canonical = executable(&path)?;
        if !allowed.iter().any(|expected| {
            expected
                .image
                .as_os_str()
                .eq_ignore_ascii_case(canonical.as_os_str())
        }) {
            return Err(local(format!(
                "Unexpected EaClip executable: {}. Use --host to explicitly select it.",
                path.display()
            )));
        }
        Ok((pid, path))
    }
}

async fn write_frame(stream: &mut NamedPipeClient, value: &Value) -> Result<(), Failure> {
    let data = serde_json::to_vec(value).map_err(local)?;
    if data.is_empty() || data.len() > MAX_FRAME {
        return Err(local("RPC frame exceeds 1 MiB."));
    }
    // Submit prefix and body together. No flush call or server-side disconnect wait.
    let mut frame = Vec::with_capacity(data.len() + 4);
    frame.extend_from_slice(&(data.len() as u32).to_le_bytes());
    frame.extend(data);
    stream.write_all(&frame).await.map_err(transport)
}

async fn read_frame(stream: &mut NamedPipeClient) -> Result<Value, Failure> {
    let size = stream.read_u32_le().await.map_err(transport)? as usize;
    if size == 0 || size > MAX_FRAME {
        return Err(local("Invalid RPC response frame length."));
    }
    let mut data = vec![0; size];
    stream.read_exact(&mut data).await.map_err(transport)?;
    serde_json::from_slice(&data).map_err(local)
}

fn field<'a>(value: &'a Value, pascal: &str, camel: &str) -> &'a Value {
    value
        .get(pascal)
        .or_else(|| value.get(camel))
        .unwrap_or(&Value::Null)
}

async fn call(
    stream: &mut NamedPipeClient,
    id: i64,
    method: &str,
    payload: Value,
) -> Result<Value, Failure> {
    write_frame(
        stream,
        &json!({"Version":1,"Type":"request","Id":id,"Method":method,"Payload":payload}),
    )
    .await?;
    read_reply(stream, id).await
}

async fn read_reply(stream: &mut NamedPipeClient, id: i64) -> Result<Value, Failure> {
    loop {
        let reply = read_frame(stream).await?;
        if field(&reply, "Version", "version") != 1 {
            return Err(Failure::new(
                "incompatible_protocol",
                "Unsupported host RPC version.",
                6,
            ));
        }
        if field(&reply, "Type", "type") == "request" {
            // The existing endpoint also serves Quicker callbacks. Never identify as a Quicker plugin.
            write_frame(stream, &json!({"Version":1,"Type":"error","Id":field(&reply,"Id","id"),
                "ErrorCode":"method_not_found","ErrorMessage":"CLI does not implement Quicker callbacks."})).await?;
            continue;
        }
        if field(&reply, "Id", "id") != id {
            continue;
        }
        match field(&reply, "Type", "type").as_str() {
            Some("response") => return Ok(field(&reply, "Payload", "payload").clone()),
            Some("error") => {
                if field(&reply, "ErrorCode", "errorCode")
                    == crate::invocation::FAVORITE_TEXT_REJECTED
                {
                    return Err(Failure::new(
                        crate::invocation::FAVORITE_TEXT_REJECTED,
                        "Text favorite rejected.",
                        5,
                    ));
                }
                if field(&reply, "ErrorCode", "errorCode")
                    == crate::invocation::FAVORITE_IMAGE_REJECTED
                {
                    return Err(Failure::new(
                        crate::invocation::FAVORITE_IMAGE_REJECTED,
                        field(&reply, "ErrorMessage", "errorMessage")
                            .as_str()
                            .unwrap_or("Image rejected."),
                        5,
                    ));
                }
                return Err(Failure::new(
                    "remote_error",
                    field(&reply, "ErrorMessage", "errorMessage"),
                    5,
                ));
            }
            _ => return Err(local("Invalid RPC response type.")),
        }
    }
}

async fn connect(
    options: &Options,
    allowed: &[HostTarget],
    pipe: &str,
) -> Result<(NamedPipeClient, bool), Failure> {
    let mut launched = false;
    loop {
        match ClientOptions::new().open(pipe) {
            Ok(stream) => return Ok((stream, launched)),
            Err(error) if error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) => {
                if !launched {
                    if options.no_start {
                        return Err(Failure::new("not_running", "EaClip is not running.", 3));
                    }
                    let host = allowed.first().ok_or_else(|| {
                        Failure::new(
                            "not_installed",
                            "No local host was found; use --host <EXE>.",
                            3,
                        )
                    })?;
                    launch(host, options.script_test)?;
                    launched = true;
                }
                // Existing-instance exits are normal when two callers race to launch.
            }
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {}
            Err(error) => return Err(transport(error)),
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn require_image_host(info: &Value, test: bool, status: bool) -> Result<(), Failure> {
    if info["favorite_image_version"] != 1
        || info["test_profile"] != test
        || (test && info["capture_enabled"] != false)
    {
        return Err(local(
            "EaClip does not support favorite PNG import in the selected profile.",
        ));
    }
    if status
        && (info["favorite_image_status_version"] != 1 || !info["capture_enabled"].is_boolean())
    {
        return Err(local("EaClip does not support favorite image status."));
    }
    Ok(())
}

fn add_image_capabilities(result: &mut Value, action: &Action, info: &Value) {
    if info["favorite_image_version"] == 1
        && matches!(
            action,
            Action::Status | Action::FavoriteImage(_) | Action::FavoriteImageStatus(_)
        )
    {
        result["favoriteImageVersion"] = json!(1);
        if matches!(action, Action::Status) {
            result["expectedHostPidSupported"] = json!(true);
        }
        if info["favorite_image_status_version"] == 1 && !matches!(action, Action::FavoriteImage(_))
        {
            result["favoriteImageStatusVersion"] = json!(1);
        }
    }
}

fn timeout() -> Failure {
    Failure::new(
        "timeout",
        "The host deadline expired; a submitted command is not retried.",
        4,
    )
}

pub fn run(options: Options) -> Result<Value, Failure> {
    let image_import = matches!(&options.action, Action::FavoriteImage(_));
    let image_status = matches!(&options.action, Action::FavoriteImageStatus(_));
    let image_command = image_import || image_status;
    let text_status = matches!(&options.action, Action::FavoriteTextStatus(_));
    let text_command = text_status || matches!(&options.action, Action::FavoriteText(_));
    let favorite_command = image_command || text_command;
    if favorite_command {
        if !options.no_start || options.target.is_some() {
            return Err(local(
                "Favorite commands require a running host without target context.",
            ));
        }
        favorite_image::check_volume(
            options
                .host
                .as_deref()
                .ok_or_else(|| local("Missing explicit host."))?,
        )?;
        favorite_image::check_volume(
            options
                .expected_root
                .as_deref()
                .ok_or_else(|| local("Missing explicit data root."))?,
        )?;
    }
    // Capture the external foreground before creating or showing a host window.
    let foreground = if favorite_command || matches!(options.action, Action::Status) {
        0
    } else {
        (unsafe { GetForegroundWindow() }) as isize as i64
    };
    let expected_root = options
        .expected_root
        .as_deref()
        .map(crate::invocation::checked_root)
        .transpose()
        .map_err(local)?;
    let mut allowed = hosts(options.host.as_deref())?;
    if let Some(root) = &expected_root {
        for host in &mut allowed {
            host.data_root = Some(root.clone());
        }
    }
    let pipe = if options.script_test {
        format!(
            r"\\.\pipe\{}",
            crate::invocation::test_pipe_name(
                expected_root
                    .as_deref()
                    .ok_or_else(|| local("Missing explicit test root."))?
            )
            .map_err(local)?
        )
    } else {
        PIPE.to_owned()
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(local)?;
    let mut submitted = false;
    let result = runtime.block_on(async {
        tokio::time::timeout(options.timeout, async {
            let began = Instant::now();
            let (mut stream, started) = connect(&options, &allowed, &pipe).await?;
            let (pid, image) = peer(&stream, &allowed)?;
            let expected_pid = match &options.action {
                Action::FavoriteText(text) | Action::FavoriteTextStatus(text) => {
                    Some(text.expected_host_pid)
                }
                Action::FavoriteImage(import) => import.expected_host_pid,
                Action::FavoriteImageStatus(query) => query.expected_host_pid,
                _ => None,
            };
            favorite_image::verify_host_pid(expected_pid, pid)?;
            let version = call(&mut stream, 1, "cliphost.getFileVersion", Value::Null).await?;
            if !version.is_string() {
                return Err(local("The host returned an invalid version."));
            }
            let connection_ms = began.elapsed().as_secs_f64() * 1000.0;
            let mut response = json!({"ok":true,"state":"ready","message":"EaClip is ready.",
                "result":{"processId":pid,"executable":image,"version":version,"started":started},
                "connectMs":connection_ms});
            if let Some(root) = &expected_root {
                let info =
                    call(&mut stream, 2, crate::invocation::INFO_METHOD, Value::Null).await?;
                let actual = info["data_root"]
                    .as_str()
                    .ok_or_else(|| local("Invalid explicit invocation information."))?;
                if image_command {
                    require_image_host(&info, options.script_test, image_status)?;
                }
                if text_command
                    && (info["favorite_text_version"] != 1
                        || info["favorite_text_status_version"] != 1
                        || info["test_profile"] != options.script_test
                        || !info["capture_enabled"].is_boolean())
                {
                    return Err(local(
                        "EaClip does not support text favorites in this profile.",
                    ));
                }
                if favorite_command {
                    favorite_image::check_volume(Path::new(actual))?;
                }
                if info["schema_version"] != 1
                    || (!favorite_command && info["target_context_version"] != 1)
                    || !crate::invocation::same_root(root, Path::new(actual)).map_err(local)?
                {
                    return Err(local(
                        "Explicit invocation data root does not match the connected host.",
                    ));
                }
                if options.script_test
                    && (info["test_profile"] != true || info["capture_enabled"] != false)
                {
                    return Err(local(
                        "Script-test host did not confirm the non-capturing QA profile.",
                    ));
                }
                response["result"]["testProfile"] = info["test_profile"].clone();
                response["result"]["captureEnabled"] = info["capture_enabled"].clone();
                response["result"]["dataRoot"] = json!(actual);
                add_image_capabilities(&mut response["result"], &options.action, &info);
                if (text_command || matches!(options.action, Action::Status))
                    && info["favorite_text_version"] == 1
                    && info["favorite_text_status_version"] == 1
                {
                    response["result"]["favoriteTextVersion"] = json!(1);
                    response["result"]["favoriteTextStatusVersion"] = json!(1);
                    response["result"]["expectedHostPidSupported"] = json!(true);
                }
                if !favorite_command {
                    response["result"]["targetContextVersion"] = json!(1);
                }
            }
            let (method, payload) = match &options.action {
                Action::Status | Action::Start => return Ok(response),
                Action::FavoriteText(text) | Action::FavoriteTextStatus(text) => {
                    let root = expected_root
                        .as_deref()
                        .ok_or_else(|| local("Missing explicit data root."))?;
                    let payload = text.payload(
                        root,
                        options.script_test,
                        text_status,
                        options.timeout.saturating_sub(began.elapsed()),
                    )?;
                    if began.elapsed() >= options.timeout {
                        return Err(timeout());
                    }
                    let method = if text_status {
                        crate::invocation::FAVORITE_TEXT_STATUS_METHOD
                    } else {
                        crate::invocation::FAVORITE_TEXT_METHOD
                    };
                    submitted = !text_status;
                    let reply = call(&mut stream, 3, method, payload).await?;
                    let receipt = text.receipt(&reply, text_status)?;
                    response["result"]
                        .as_object_mut()
                        .unwrap()
                        .extend(receipt.as_object().unwrap().clone());
                    response["state"] = json!(if text_status { "checked" } else { "confirmed" });
                    response["submitted"] = json!(submitted);
                    response["message"] = json!(format!(
                        "Text favorite: {}.",
                        receipt["status"].as_str().unwrap()
                    ));
                    return Ok(response);
                }
                Action::FavoriteImageStatus(query) => {
                    let root = expected_root
                        .as_deref()
                        .ok_or_else(|| local("Missing explicit data root."))?;
                    let payload = query.payload(root, options.script_test)?;
                    let reply = call(
                        &mut stream,
                        3,
                        crate::invocation::FAVORITE_IMAGE_STATUS_METHOD,
                        payload,
                    )
                    .await?;
                    let (receipt, message) = query.receipt(reply)?;
                    response["result"].as_object_mut().unwrap().extend(receipt);
                    response["state"] = json!("checked");
                    response["submitted"] = json!(false);
                    response["message"] = json!(message);
                    return Ok(response);
                }
                Action::FavoriteImage(image) => {
                    let root = expected_root
                        .as_deref()
                        .ok_or_else(|| local("Missing explicit data root."))?;
                    let (frame, info) = image.prepare(root, options.script_test, 3)?;
                    // Local file IO and encoding are synchronous. Never submit after their deadline.
                    if began.elapsed() >= options.timeout {
                        return Err(timeout());
                    }
                    submitted = true;
                    stream.write_all(&frame).await.map_err(transport)?;
                    drop(frame);
                    let receipt = image.receipt(&info, read_reply(&mut stream, 3).await?)?;
                    response["result"].as_object_mut().unwrap().extend(receipt);
                    response["state"] = json!("confirmed");
                    response["message"] = json!("EaClip verified the favorite PNG.");
                    return Ok(response);
                }
                Action::Quit => ("cliphost.requestGracefulShutdown", Value::Null),
                Action::Verb(line) if options.target.is_some() => (
                    crate::invocation::RUN_METHOD,
                    serde_json::to_value(crate::invocation::BoundVerb {
                        schema_version: 1,
                        expected_data_root: expected_root
                            .clone()
                            .ok_or_else(|| local("Missing explicit data root."))?,
                        command: line.clone(),
                        target: options.target.clone().unwrap(),
                    })
                    .map_err(local)?,
                ),
                Action::Verb(line) => (
                    "cliphost.runVerb",
                    json!({"Line":line,"RunContext":{
                    "TargetWindowHandle":foreground,"IsAutomaticRun":false,"TriggerType":0}}),
                ),
            };
            if matches!(options.action, Action::Verb(_)) {
                unsafe {
                    AllowSetForegroundWindow(pid);
                }
            }
            if let Some(target) = &options.target {
                target
                    .validate_at(crate::invocation::now_ms())
                    .map_err(local)?;
            }
            submitted = true;
            let accepted = call(
                &mut stream,
                if expected_root.is_some() { 3 } else { 2 },
                method,
                payload,
            )
            .await?;
            if options.target.is_some() {
                if accepted["accepted"] != true
                    || accepted["target_context_verified"] != true
                    || accepted["scope"] != "existing_verb_accepted"
                {
                    return Err(local("Invalid explicit-target command acceptance."));
                }
                let actual = accepted["data_root"]
                    .as_str()
                    .ok_or_else(|| local("Missing accepted data root."))?;
                if !crate::invocation::same_root(
                    expected_root.as_deref().unwrap(),
                    Path::new(actual),
                )
                .map_err(local)?
                {
                    return Err(local("Accepted data root changed."));
                }
                response["result"]["targetContextVerified"] = json!(true);
            }
            if matches!(options.action, Action::Verb(_))
                && options.target.is_none()
                && accepted != true
            {
                submitted = false; // A definite rejection is not an ambiguous transport failure.
                return Err(Failure::new(
                    "command_rejected",
                    "EaClip rejected the command.",
                    5,
                ));
            }
            response["state"] = json!("accepted");
            response["message"] = json!("Command accepted by EaClip.");
            Ok(response)
        })
        .await
    });
    result
        .unwrap_or_else(|_| Err(timeout()))
        .map_err(|mut error| {
            if text_command && error.code == "remote_error" {
                error.message = "EaClip could not verify the text favorite.".into();
            }
            if image_status
                && matches!(
                    error.code,
                    "remote_error" | crate::invocation::FAVORITE_IMAGE_REJECTED
                )
            {
                error.message = "EaClip could not check the favorite image status.".into();
            }
            error.submitted = submitted
                && (image_import
                    || text_command
                    || options.target.is_some()
                    || error.code != "remote_error");
            error
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::windows::named_pipe::ServerOptions;

    #[test]
    fn favorite_image_status_advertises_pid_check_only_with_host_support() {
        let info = json!({"favorite_image_version":1});
        let mut result = json!({});
        add_image_capabilities(&mut result, &Action::Status, &info);
        assert_eq!(
            result,
            json!({"favoriteImageVersion":1, "expectedHostPidSupported":true})
        );
        for unsupported in [json!({}), json!({"favorite_image_version":2})] {
            let mut result = json!({});
            add_image_capabilities(&mut result, &Action::Status, &unsupported);
            assert_eq!(result, json!({}));
        }
        let mut result = json!({});
        add_image_capabilities(&mut result, &Action::Start, &info);
        assert_eq!(result, json!({}));
    }

    #[test]
    fn favorite_image_status_needs_both_capabilities_and_a_matching_profile() {
        let query = Action::FavoriteImageStatus(Box::new(favorite_image::FavoriteImageStatus {
            request_id: "a".repeat(32),
            expected_host_pid: None,
            sha256: None,
            parent_id: None,
            title: None,
        }));
        let info = json!({"test_profile":true, "capture_enabled":false,
            "favorite_image_version":1, "favorite_image_status_version":1});
        assert!(require_image_host(&info, true, true).is_ok());
        assert!(require_image_host(&info, false, true).is_err());
        let mut normal = info.clone();
        normal["test_profile"] = json!(false);
        normal["capture_enabled"] = json!(true);
        assert!(require_image_host(&normal, false, true).is_ok());
        normal["capture_enabled"] = json!({"private":"ignored"});
        assert!(require_image_host(&normal, false, true).is_err());
        for action in [&Action::Status, &query] {
            let mut result = json!({});
            add_image_capabilities(&mut result, action, &info);
            assert_eq!(result["favoriteImageVersion"], 1);
            assert_eq!(result["favoriteImageStatusVersion"], 1);
            for field in ["favorite_image_version", "favorite_image_status_version"] {
                for version in [json!(null), json!(2), json!("1")] {
                    let mut unsupported = info.clone();
                    unsupported[field] = version;
                    assert!(require_image_host(&unsupported, true, true).is_err());
                    let mut result = json!({});
                    add_image_capabilities(&mut result, action, &unsupported);
                    assert!(result.get("favoriteImageStatusVersion").is_none());
                }
            }
        }
    }

    #[test]
    fn favorite_image_checks_profile_and_capability_before_reading_the_file() {
        let mut info =
            json!({"test_profile":false,"favorite_image_version":1,"capture_enabled":true});
        assert!(require_image_host(&info, false, false).is_ok());
        assert!(require_image_host(&info, true, false).is_err());
        info["test_profile"] = json!(true);
        assert!(require_image_host(&info, false, false).is_err());
        assert!(require_image_host(&info, true, false).is_err());
        info["capture_enabled"] = json!(false);
        assert!(require_image_host(&info, true, false).is_ok());
        for field in ["capture_enabled", "favorite_image_version", "test_profile"] {
            let mut invalid = info.clone();
            invalid.as_object_mut().unwrap().remove(field);
            assert!(require_image_host(&invalid, true, false).is_err());
        }
    }

    #[test]
    fn real_pipe_handles_callbacks_partial_frames_and_bounded_stalls() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let name = format!(r"\\.\pipe\eaclip-cli-test-{}", std::process::id());
            let server = ServerOptions::new()
                .first_pipe_instance(true)
                .reject_remote_clients(true)
                .create(&name)
                .unwrap();
            let mut client = ClientOptions::new().open(&name).unwrap();
            server.connect().await.unwrap();
            // Verify the real server PID/image rather than trusting JSON identity fields.
            let expected = HostTarget {
                image: executable(&std::env::current_exe().unwrap()).unwrap(),
                data_root: None,
            };
            assert_eq!(peer(&client, &[expected]).unwrap().0, std::process::id());
            assert!(peer(&client, &[]).is_err());
            let (mut reader, mut writer) = tokio::io::split(server);
            let exchange = tokio::spawn(async move {
                let len = reader.read_u32_le().await.unwrap() as usize;
                let mut data = vec![0; len];
                reader.read_exact(&mut data).await.unwrap();
                assert_eq!(
                    serde_json::from_slice::<Value>(&data).unwrap()["Method"],
                    "cliphost.getFileVersion"
                );
                for value in [
                    json!({"Version":1,"Type":"request","Id":99,"Method":"quicker.ping"}),
                    json!({"Version":1,"Type":"response","Id":1,"Payload":"0.32.6"}),
                ] {
                    let data = serde_json::to_vec(&value).unwrap();
                    let frame = [&(data.len() as u32).to_le_bytes()[..], &data].concat();
                    for chunk in frame.chunks(3) {
                        writer.write_all(chunk).await.unwrap();
                    }
                }
                let len = reader.read_u32_le().await.unwrap() as usize;
                let mut data = vec![0; len];
                reader.read_exact(&mut data).await.unwrap();
                assert_eq!(
                    serde_json::from_slice::<Value>(&data).unwrap()["ErrorCode"],
                    "method_not_found"
                );
                tokio::time::sleep(Duration::from_millis(100)).await;
            });
            assert_eq!(
                call(&mut client, 1, "cliphost.getFileVersion", Value::Null)
                    .await
                    .unwrap(),
                "0.32.6"
            );
            assert!(
                tokio::time::timeout(Duration::from_millis(10), read_frame(&mut client))
                    .await
                    .is_err()
            );
            exchange.await.unwrap();
        });
    }
}
