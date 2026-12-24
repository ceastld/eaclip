use super::{Outcome, Plan, HELPER};
use crate::{
    cleanup::{entries, payload_file, remove_flat, KEEP_VERSIONS},
    package::{self, reject_links, Version},
    Result,
};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

const LEASE: &str = ".active";

pub(super) fn lease(stage: &Path) -> Result<File> {
    let file = File::create_new(stage.join(LEASE))?;
    file.try_lock().map_err(std::io::Error::from)?;
    Ok(file)
}

pub(crate) fn with_stage<T>(
    stages: &Path,
    prepare: impl FnOnce(&Path, File) -> Result<T>,
) -> Result<T> {
    let stage = stages.join(Uuid::new_v4().to_string());
    fs::create_dir(&stage)?;
    let result = lease(&stage).and_then(|file| prepare(&stage, file));
    if result.is_err() {
        // Nothing has been installed. This also handles partially extracted ZIPs.
        discard_download(&stage);
        discard_helper(&stage);
        let _ = remove_flat(&stage, control_file);
    }
    result
}

pub(super) fn discard_download(stage: &Path) {
    let archive = stage.join("package.zip");
    if reject_links(&archive).is_ok() {
        let _ = fs::remove_file(archive);
    }
    let _ = remove_flat(&stage.join("payload"), payload_file);
}

fn discard_helper(stage: &Path) {
    let _ = remove_flat(&stage.join("helper"), |n| {
        n == HELPER || (n.ends_with(".dll") && package::safe_name(n))
    });
}

fn uuid(name: &str) -> bool {
    Uuid::parse_str(name).is_ok_and(|id| id.to_string() == name)
}

fn control_file(name: &str) -> bool {
    matches!(name, LEASE | "plan.json" | "update.log" | "journal.jsonl")
        || name
            .strip_prefix(".signal-")
            .and_then(|n| n.strip_suffix(".tmp"))
            .is_some_and(uuid)
        || ["ready-", "cancel-", "authorize-", "result-", "last-result-"]
            .iter()
            .any(|prefix| {
                name.strip_prefix(prefix)
                    .and_then(|n| n.strip_suffix(".json"))
                    .is_some_and(uuid)
            })
}

struct Completed {
    version: Version,
    time: u64,
    stage: PathBuf,
}

fn outcome(path: &Path) -> Option<Outcome> {
    serde_json::from_slice(&package::read_limited(path, 64 * 1024).ok()?).ok()
}

// Called under the startup/install mutex. The parent also holds a file lock
// from download through any cancelled/retried handshake, before the helper
// takes that mutex. A crashed process releases both OS locks automatically.
pub(crate) fn maintain(root: &Path) {
    prune(root, None);
}

pub(super) fn prune(root: &Path, installing: Option<&Plan>) {
    let stages = root.join(".cliphost-updates");
    let Ok(dirs) = entries(&stages) else { return };
    let latest = outcome(&stages.join("last-result.json"));
    let mut completed = Vec::new();
    for entry in dirs.flatten() {
        if !entry.file_name().to_str().is_some_and(uuid)
            || !entry.file_type().is_ok_and(|t| t.is_dir())
        {
            continue;
        }
        let stage = entry.path();
        if reject_links(&stage).is_err() {
            continue;
        }
        let Ok(stage) = fs::canonicalize(stage) else {
            continue;
        };
        if installing.is_some_and(|p| p.stage == stage) {
            continue;
        }
        if let Ok(Some(item)) = inspect(&stage, latest.as_ref()) {
            completed.push(item);
        }
    }
    completed.sort_by_key(|c| std::cmp::Reverse((c.version, c.time)));
    let mut kept = BTreeSet::new();
    if let Some(plan) = installing {
        if let Ok(version) = Version::parse(&plan.new_version) {
            kept.insert(version);
        }
    }
    for item in completed {
        if kept.len() < KEEP_VERSIONS && kept.insert(item.version) {
            continue;
        }
        let rollback = item.stage.join("rollback");
        if rollback.try_exists().unwrap_or(true) && remove_flat(&rollback, payload_file).is_err() {
            continue;
        }
        let _ = remove_flat(&item.stage, control_file);
    }
}

fn inspect(stage: &Path, latest: Option<&Outcome>) -> Result<Option<Completed>> {
    let lock = stage.join(LEASE);
    let lease = if lock.try_exists()? {
        reject_links(&lock)?;
        let file = File::options().read(true).write(true).open(lock)?;
        file.try_lock().map_err(std::io::Error::from)?;
        Some(file)
    } else {
        None
    };
    let mut success = None;
    let mut has_plan = false;
    for entry in entries(stage)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return Ok(None);
        };
        reject_links(&entry.path())?;
        if entry.file_type()?.is_dir() && matches!(name, "payload" | "helper" | "rollback") {
            continue;
        }
        if !entry.file_type()?.is_file() || !(name == "package.zip" || control_file(name)) {
            return Ok(None);
        }
        has_plan |= name == "plan.json";
        if name.starts_with("result-") {
            if let Some(result) = outcome(&entry.path())
                .filter(|r| r.status == "updated" && r.log_path == stage.join("update.log"))
            {
                success = Some(result);
            }
        }
    }
    let rollback = stage.join("rollback");
    let mut completed = None;
    if has_plan {
        let plan: Plan = serde_json::from_slice(&package::read_limited(
            &stage.join("plan.json"),
            128 * 1024,
        )?)?;
        if plan.format != 1
            || plan.stage != stage
            || plan.executable != plan.install_root.join(package::EXE)
            || stage.parent() != Some(plan.install_root.join(".cliphost-updates").as_path())
        {
            return Ok(None);
        }
        if lease.is_none()
            && success.is_none()
            && crate::platform::Process::open(
                plan.parent_pid,
                &plan.executable,
                Some(plan.parent_created),
            )
            .is_ok_and(|p| !p.exited().unwrap_or(false))
        {
            return Ok(None);
        }
        if let Some(done) = success.filter(|r| r.version == plan.new_version) {
            completed = Some(Completed {
                version: Version::parse(&plan.new_version)?,
                time: done.time_unix,
                stage: stage.to_owned(),
            });
        }
    } else if lease.is_none()
        && fs::metadata(stage)?
            .modified()?
            .elapsed()
            .unwrap_or_default()
            < Duration::from_secs(86400)
    {
        // Legacy downloads have no lease or plan until extraction finishes.
        return Ok(None);
    }
    discard_download(stage);
    discard_helper(stage);
    if completed.is_none() && rollback.try_exists()? {
        // Never discard a failed or interrupted transaction's recovery files.
        if entries(&rollback)?.next().is_some() {
            return Ok(None);
        }
        fs::remove_dir(rollback)?;
    }
    if completed.is_none() && latest.is_none_or(|r| r.log_path != stage.join("update.log")) {
        let _ = remove_flat(stage, control_file);
    }
    Ok(completed)
}
