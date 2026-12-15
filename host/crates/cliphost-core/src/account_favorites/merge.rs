//! Merge complete portable snapshots. The caller validates the resulting graph
//! and its resource manifest before publishing or applying any change.
use super::Snapshot;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub(super) fn merge(
    base: &Snapshot,
    local: &Snapshot,
    remote: &Snapshot,
) -> Result<Snapshot, String> {
    let importing = base.version == 0 && base.entries.is_empty() && base.roots.is_empty();
    let roots = if importing {
        // Do not change the first cloud folder (the default destination) or
        // restore a local root that the cloud has moved inside another folder.
        let known: HashSet<_> = remote.roots.iter().collect();
        let mut roots = remote.roots.clone();
        for id in &local.roots {
            if !known.contains(id)
                && !remote
                    .entries
                    .get(&format!("favor/{id}"))
                    .is_some_and(|v| is_folder(v) && v["record"]["parentId"].is_string())
            {
                roots.push(id.clone());
            }
        }
        roots
    } else {
        merge_order(&base.roots, &local.roots, &remote.roots)?
    };
    let mut result = Snapshot {
        version: remote.version,
        roots,
        entries: BTreeMap::new(),
    };
    let mut copies = Vec::new();
    let keys: BTreeSet<_> = local.entries.keys().chain(remote.entries.keys()).collect();
    for key in keys {
        let old = base.entries.get(key);
        let left = local.entries.get(key);
        let right = remote.entries.get(key);
        let winner = if left == right || left == old {
            right
        } else if right == old {
            left
        } else if importing
            && left.zip(right).is_some_and(|(a, b)| {
                !is_folder(a) && !is_folder(b) && import_fields(a) == import_fields(b)
            })
        {
            // Older desktop versions omitted default fields or rewrote timestamps.
            // Keep the original cloud document byte-for-byte when content matches.
            right
        } else if [old, left, right].into_iter().flatten().any(is_folder) {
            let (Some(a), Some(b)) = (
                left.filter(|e| is_folder(e)),
                right.filter(|e| is_folder(e)),
            ) else {
                return Err("收藏夹被同时修改和删除或转换类型，请先处理目录冲突。".into());
            };
            result
                .entries
                .insert(key.clone(), merge_folder(old, a, b, importing)?);
            continue;
        } else {
            // Edit/edit keeps the remote original. For edit/delete the original
            // stays deleted and the edited text or attachment survives separately.
            match (left, right) {
                (Some(a), Some(b)) if a["record"]["parentId"] != b["record"]["parentId"] => {
                    return Err("同一收藏被同时移动和修改，请先处理所属目录冲突。".into());
                }
                (Some(a), _) => copies.push(a),
                (_, Some(b)) => copies.push(b),
                _ => unreachable!("key came from at least one replica"),
            }
            right.filter(|_| left.is_some())
        };
        if let Some(entry) = winner {
            result.entries.insert(key.clone(), entry.clone());
        }
    }
    keep_copies(&mut result, copies)?;
    Ok(result)
}

fn is_folder(entry: &Value) -> bool {
    entry["record"]["isFolder"] == true
}

// Compare both representations, including opaque document fields and resource
// identities. These exceptions are only for an import with no common ancestor.
fn import_fields(entry: &Value) -> Value {
    let folder = is_folder(entry);
    let mut value = entry.clone();
    // The legacy action projection serializes Item.ActionItem into bodyText.
    // Different serializers can order its keys differently. Only compare as
    // an object when the projection exactly reproduces that source document.
    if entry["record"]["kind"] == "ActionClipItem" {
        let action = &entry["document"]["Item"]["ActionItem"];
        if action.is_object()
            && entry["record"]["bodyText"].as_str() == Some(action.to_string().as_str())
        {
            value["record"]["bodyText"] = action.clone();
        }
    }
    for field in ["record", "document"] {
        if let Some(obj) = value[field].as_object_mut() {
            obj.retain(|key, v| match key.to_ascii_lowercase().as_str() {
                "createtime" | "updatetime" => false,
                "children" => !folder && !v.as_array().is_some_and(Vec::is_empty),
                "parentid" => !folder && !v.is_null(),
                "name" if folder && field == "record" => false,
                "title" if folder && field == "document" => false,
                "istop" => v.as_bool() != Some(false),
                "subindex" => v.as_i64() != Some(0),
                "icon" | "sourceprocessname" => v.as_str() != Some(""),
                "sourceclipid" => !v.is_null(),
                _ => true,
            });
        }
    }
    value
}

// Preserve the order of surviving baseline members. Additions on the other
// side attach to the next shared member, retaining the order of each run.
fn merge_order(
    base: &[String],
    local: &[String],
    remote: &[String],
) -> Result<Vec<String>, String> {
    if local == base || local == remote {
        return Ok(remote.to_vec());
    }
    if remote == base {
        return Ok(local.to_vec());
    }
    let before: HashSet<_> = base.iter().collect();
    let left: HashSet<_> = local.iter().collect();
    let right: HashSet<_> = remote.iter().collect();
    if before.len() != base.len() || left.len() != local.len() || right.len() != remote.len() {
        return Err("收藏中存在重复的目录成员，已停止同步。".into());
    }
    let unchanged: Vec<_> = base
        .iter()
        .filter(|id| left.contains(id) && right.contains(id))
        .collect();
    let left_order: Vec<_> = local
        .iter()
        .filter(|id| before.contains(id) && right.contains(id))
        .collect();
    let right_order: Vec<_> = remote
        .iter()
        .filter(|id| before.contains(id) && left.contains(id))
        .collect();
    if left_order != unchanged && right_order != unchanged && left_order != right_order {
        return Err("两台设备同时调整了收藏顺序，请先处理排序冲突。".into());
    }
    let (primary, secondary, known, other) = if left_order != unchanged {
        (local, remote, left, right)
    } else {
        (remote, local, right, left)
    };
    let mut insertions = HashMap::new();
    let mut pending = Vec::new();
    for id in secondary {
        if known.contains(id) {
            if !pending.is_empty() {
                insertions.insert(id, std::mem::take(&mut pending));
            }
        } else if !before.contains(id) {
            pending.push(id.clone());
        }
    }
    let mut result = Vec::new();
    for id in primary {
        if before.contains(id) && !other.contains(id) {
            continue;
        }
        if let Some(batch) = insertions.remove(id) {
            result.extend(batch);
        }
        result.push(id.clone());
    }
    result.extend(pending);
    Ok(result)
}

fn folder_metadata(entry: &Value) -> Value {
    let mut metadata = entry.clone();
    for field in ["record", "document"] {
        if let Some(object) = metadata[field].as_object_mut() {
            object.retain(|name, _| {
                !name.eq_ignore_ascii_case("children") && !name.eq_ignore_ascii_case("updateTime")
            });
        }
    }
    metadata
}

fn set_document_field(entry: &mut Value, name: &str, value: Value) {
    if let Some(document) = entry["document"].as_object_mut() {
        let key = document
            .keys()
            .find(|key| key.eq_ignore_ascii_case(name))
            .cloned()
            .unwrap_or_else(|| name.to_string());
        document.insert(key, value);
    }
}

fn children(entry: &Value) -> Result<Vec<String>, String> {
    serde_json::from_value(entry["record"]["children"].clone())
        .map_err(|_| "收藏夹成员列表无效，已停止同步。".to_string())
}

fn set_children(folder: &mut Value, members: Vec<String>) {
    let value = Value::Array(members.into_iter().map(Value::String).collect());
    folder["record"]["children"] = value.clone();
    set_document_field(folder, "Children", value);
}

fn merge_folder(
    base: Option<&Value>,
    local: &Value,
    remote: &Value,
    importing: bool,
) -> Result<Value, String> {
    let old = base.map(folder_metadata);
    let left = folder_metadata(local);
    let right = folder_metadata(remote);
    let mut merged = if left == right
        || Some(&left) == old.as_ref()
        || (importing && import_fields(local) == import_fields(remote))
    {
        remote.clone()
    } else if Some(&right) == old.as_ref() {
        local.clone()
    } else {
        return Err("同一收藏夹在两台设备上有不同修改，请先处理目录冲突。".into());
    };
    let before = base.map(children).transpose()?.unwrap_or_default();
    set_children(
        &mut merged,
        merge_order(&before, &children(local)?, &children(remote)?)?,
    );
    Ok(merged)
}

fn keep_copies(snapshot: &mut Snapshot, originals: Vec<&Value>) -> Result<(), String> {
    // Group by parent so many conflicting items in a single folder require
    // just one pass through its members.
    let mut additions: BTreeMap<&str, BTreeMap<&str, String>> = BTreeMap::new();
    for original in originals {
        let old_id = original["record"]["id"].as_str().ok_or("收藏缺少标识。")?;
        // A lost commit acknowledgement can cause the same merge to run again.
        // The portable bytes include the original ID, content and resource identities.
        let bytes = serde_json::to_vec(original).map_err(|_| "无法创建收藏冲突副本。")?;
        let id = blake3::hash(&bytes).to_hex()[..32].to_owned();
        let key = format!("favor/{id}");
        let mut copy = original.clone();
        let title = format!(
            "{}（冲突副本）",
            original["record"]["name"].as_str().unwrap_or_default()
        );
        copy["record"]["id"] = json!(id);
        copy["record"]["name"] = json!(title);
        set_document_field(&mut copy, "Id", json!(id));
        set_document_field(&mut copy, "Title", json!(title));

        if let Some(owner) = original["record"]["parentId"].as_str() {
            if snapshot.entries.contains_key(&format!("favor/{owner}")) {
                additions.entry(owner).or_default().insert(old_id, id);
            } else {
                // The other device deleted the owning folder. Keep the edit at root.
                copy["record"]["parentId"] = Value::Null;
                set_document_field(&mut copy, "ParentId", Value::Null);
            }
        }
        if let Some(existing) = snapshot.entries.get(&key) {
            if existing != &copy {
                return Err("收藏冲突副本已被修改，已保留两端数据。".into());
            }
        } else {
            snapshot.entries.insert(key, copy);
        }
    }
    for (owner, mut copies) in additions {
        let key = format!("favor/{owner}");
        let folder = snapshot
            .entries
            .get(&key)
            .filter(|entry| is_folder(entry))
            .ok_or("收藏冲突副本的上级目录无效。")?;
        let members = children(folder)?;
        let existing: HashSet<_> = members.iter().collect();
        copies.retain(|_, id| !existing.contains(id));
        if copies.is_empty() {
            continue;
        }
        let mut ordered = Vec::with_capacity(members.len() + copies.len());
        for member in members {
            if let Some(copy_id) = copies.remove(member.as_str()) {
                if snapshot.entries.contains_key(&format!("favor/{member}")) {
                    ordered.push(member);
                }
                ordered.push(copy_id);
            } else {
                ordered.push(member);
            }
        }
        ordered.extend(copies.into_values());
        set_children(snapshot.entries.get_mut(&key).unwrap(), ordered);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(id: &str, members: &[&str]) -> Value {
        json!({
            "format":1, "resources":{},
            "record":{"id":id,"isFolder":true,"children":members,"parentId":null,"name":"Folder"},
            "document":{"Id":id,"Children":members,"FutureField":42}
        })
    }

    fn leaf(id: &str, text: &str) -> Value {
        json!({
            "format":1, "resources":{},
            "record":{"id":id,"isFolder":false,"children":[],"parentId":"f","name":"title","bodyText":text},
            "document":{"id":id,"Title":"title","ParentId":"f","Item":{"Text":text,"FutureField":7}}
        })
    }

    fn example() -> Snapshot {
        Snapshot {
            version: 2,
            entries: BTreeMap::from([
                ("favor/f".into(), folder("f", &["x"])),
                ("favor/x".into(), leaf("x", "initial")),
            ]),
            roots: vec!["f".into()],
        }
    }

    #[test]
    fn initial_import_preserves_both_root_lists() {
        let local = example();
        let remote = Snapshot {
            version: 4,
            entries: BTreeMap::from([("favor/g".into(), folder("g", &[]))]),
            roots: vec!["g".into()],
        };
        let merged = merge(&Snapshot::default(), &local, &remote).unwrap();
        assert_eq!(merged.version, 4);
        assert_eq!(merged.roots, ["g", "f"]);
        assert_eq!(merged.entries.len(), 3);
        assert!(merge(&Snapshot::default(), &local, &merged).unwrap() == merged);
    }

    #[test]
    fn first_join_combines_old_folder_links_and_ignores_only_legacy_defaults() {
        let mut remote = example();
        let mut local = example();
        let mut subgroup = folder("s", &["x"]);
        subgroup["record"]["name"] = json!("Cloud title");
        subgroup["record"]["parentId"] = json!("f");
        subgroup["document"]["Title"] = json!("Cloud title");
        subgroup["document"]["ParentId"] = json!("f");
        remote.entries.insert("favor/s".into(), subgroup);
        remote
            .entries
            .insert("favor/f".into(), folder("f", &["x", "s"]));
        local.roots = vec!["g".into(), "s".into(), "f".into()];
        local.entries.insert("favor/g".into(), folder("g", &["s"]));
        local
            .entries
            .insert("favor/s".into(), folder("s", &["x", "y"]));
        local.entries.insert("favor/y".into(), leaf("y", "new"));
        let x = local.entries.get_mut("favor/x").unwrap();
        x["document"]["Children"] = json!([]);
        x["document"]["IsTop"] = json!(false);
        x["document"]["SubIndex"] = json!(0);
        x["document"]["CreateTime"] = json!("earlier");
        x["record"]["updateTime"] = json!("later");

        let merged = merge(&Snapshot::default(), &local, &remote).unwrap();
        assert_eq!(merged.entries.len(), 5);
        assert_eq!(merged.roots, ["f", "g"]);
        assert_eq!(merged.entries["favor/x"], remote.entries["favor/x"]);
        assert_eq!(merged.entries["favor/s"]["record"]["name"], "Cloud title");
        assert_eq!(merged.entries["favor/s"]["document"]["ParentId"], "f");
        assert_eq!(
            merged.entries["favor/g"]["record"]["children"],
            json!(["s"])
        );
        assert_eq!(
            merged.entries["favor/s"]["document"]["Children"],
            json!(["x", "y"])
        );
        assert!(merge(&Snapshot::default(), &local, &merged).unwrap() == merged);
        assert!(merge(&remote, &remote, &merged).unwrap() == merged);
        assert!(super::super::Commit::between(&remote, &merged)
            .unwrap()
            .removes
            .is_empty());
    }

    #[test]
    fn first_join_compares_projected_action_objects_without_reordering_text() {
        let mut remote = example();
        let mut local = example();
        for (snapshot, action) in [
            (
                &mut local,
                json!({"Id":"a", "Title":"title", "Options":{"y":1,"x":2}}),
            ),
            (
                &mut remote,
                json!({"Title":"title", "Options":{"x":2,"y":1}, "Id":"a"}),
            ),
        ] {
            let entry = snapshot.entries.get_mut("favor/x").unwrap();
            entry["record"]["kind"] = json!("ActionClipItem");
            entry["record"]["bodyText"] = json!(action.to_string());
            entry["document"]["Item"] = json!({"ObjType":65, "ActionItem":action});
        }
        let join = |s: &Snapshot| merge(&Snapshot::default(), s, &remote).unwrap();
        assert!(join(&local) == remote);
        let mut changed = local.clone();
        changed.entries.get_mut("favor/x").unwrap()["record"]["executeParam"] = json!("changed");
        assert_eq!(join(&changed).entries.len(), 3);
        let item = local.entries.get_mut("favor/x").unwrap();
        item["document"]["Item"]["ActionItem"]["Options"]["x"] = json!(3);
        item["record"]["bodyText"] = json!(item["document"]["Item"]["ActionItem"].to_string());
        assert_eq!(join(&local).entries.len(), 3);
        let mut a = example();
        let mut b = a.clone();
        a.entries.get_mut("favor/x").unwrap()["record"]["bodyText"] = json!(r#"{"a":1,"b":2}"#);
        b.entries.get_mut("favor/x").unwrap()["record"]["bodyText"] = json!(r#"{"b":2,"a":1}"#);
        assert_eq!(
            merge(&Snapshot::default(), &a, &b).unwrap().entries.len(),
            3
        );
    }

    #[test]
    fn first_join_protects_changed_content_meaningful_flags_and_unknown_fields() {
        let remote = example();
        for (field, value) in [
            ("IsTop", json!(true)),
            ("SubIndex", json!(3)),
            ("Description", json!("mine")),
            ("Extension", json!(42)),
        ] {
            let mut local = remote.clone();
            local.entries.get_mut("favor/x").unwrap()["document"][field] = value;
            let merged = merge(&Snapshot::default(), &local, &remote).unwrap();
            assert_eq!(merged.entries.len(), 3);
        }
        let mut local = remote.clone();
        local
            .entries
            .insert("favor/x".into(), leaf("x", "other text"));
        let merged = merge(&Snapshot::default(), &local, &remote).unwrap();
        assert_eq!(merged.entries.len(), 3);
        local.entries.get_mut("favor/f").unwrap()["document"]["FutureField"] = json!(43);
        assert!(merge(&Snapshot::default(), &local, &remote).is_err());
    }

    #[test]
    fn added_siblings_keep_each_replica_order_and_document_extensions() {
        let old = example();
        let mut local = old.clone();
        let mut remote = old.clone();
        local.entries.insert("favor/a".into(), leaf("a", "local"));
        local
            .entries
            .insert("favor/f".into(), folder("f", &["a", "x"]));
        remote.entries.insert("favor/b".into(), leaf("b", "remote"));
        remote
            .entries
            .insert("favor/f".into(), folder("f", &["b", "x"]));
        remote.entries.get_mut("favor/f").unwrap()["record"]["updateTime"] = json!("later");
        let merged = merge(&old, &local, &remote).unwrap();
        assert_eq!(merged.entries.len(), 4);
        assert_eq!(
            merged.entries["favor/f"]["record"]["children"],
            json!(["b", "a", "x"])
        );
        assert_eq!(
            merged.entries["favor/f"]["document"]["Children"],
            json!(["b", "a", "x"])
        );
        assert_eq!(merged.entries["favor/f"]["document"]["FutureField"], 42);
    }

    #[test]
    fn deletions_follow_a_known_baseline_and_preserve_new_siblings() {
        let old = example();
        let mut local = old.clone();
        local.entries.remove("favor/x");
        local.entries.insert("favor/f".into(), folder("f", &[]));
        let mut remote = old.clone();
        remote.entries.insert("favor/z".into(), leaf("z", "new"));
        remote
            .entries
            .insert("favor/f".into(), folder("f", &["x", "z"]));
        for (a, b) in [(&local, &remote), (&remote, &local)] {
            let merged = merge(&old, a, b).unwrap();
            assert!(!merged.entries.contains_key("favor/x"));
            assert!(merged.entries.contains_key("favor/z"));
            assert_eq!(
                merged.entries["favor/f"]["record"]["children"],
                json!(["z"])
            );
        }
    }

    #[test]
    fn concurrent_edit_keeps_a_stable_copy_and_original_with_matching_legacy_ids() {
        let old = example();
        let mut local = old.clone();
        let mut remote = old.clone();
        local.entries.insert("favor/x".into(), leaf("x", "ours"));
        remote.entries.insert("favor/x".into(), leaf("x", "theirs"));
        let merged = merge(&old, &local, &remote).unwrap();
        assert_eq!(merged.entries.len(), 3);
        assert_eq!(merged.entries["favor/x"], remote.entries["favor/x"]);
        let members = children(&merged.entries["favor/f"]).unwrap();
        assert_eq!(members[0], "x");
        let id = &members[1];
        let copy = &merged.entries[&format!("favor/{id}")];
        assert_eq!(copy["record"]["id"], id.as_str());
        assert_eq!(copy["record"]["bodyText"], "ours");
        assert_eq!(copy["document"]["id"], id.as_str());
        assert_eq!(copy["document"]["Title"], copy["record"]["name"]);
        assert_eq!(copy["document"]["Item"]["FutureField"], 7);
        assert_eq!(copy["document"]["ParentId"], "f");
        assert!(merge(&old, &local, &merged).unwrap() == merged);
    }

    #[test]
    fn delete_against_an_edit_promotes_the_copy_if_its_folder_is_gone() {
        let old = example();
        let mut local = old.clone();
        local.entries.insert("favor/x".into(), leaf("x", "edited"));
        let remote = Snapshot::default();
        for (a, b) in [(&local, &remote), (&remote, &local)] {
            let merged = merge(&old, a, b).unwrap();
            assert!(merged.roots.is_empty());
            assert_eq!(merged.entries.len(), 1);
            assert!(!merged.entries.contains_key("favor/x"));
            let copy = merged.entries.values().next().unwrap();
            assert!(copy["record"]["parentId"].is_null());
            assert!(copy["document"]["ParentId"].is_null());
            assert_eq!(copy["record"]["bodyText"], "edited");
        }
    }

    #[test]
    fn conflicting_folder_moves_and_renames_are_rejected() {
        let ids = |values: [&str; 3]| values.map(str::to_owned);
        assert!(merge_order(
            &ids(["a", "b", "c"]),
            &ids(["b", "a", "c"]),
            &ids(["c", "b", "a"])
        )
        .is_err());
        let old = example();
        let mut local = old.clone();
        let mut remote = old.clone();
        local.entries.get_mut("favor/f").unwrap()["record"]["name"] = json!("ours");
        remote.entries.get_mut("favor/f").unwrap()["record"]["name"] = json!("theirs");
        assert!(merge(&old, &local, &remote).is_err());
    }
}
