use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn name(root: &Path, path: &Path) -> Result<String, String> {
    path.strip_prefix(root)
        .map_err(|e| e.to_string())?
        .to_str()
        .map(|s| s.replace('\\', "/"))
        .ok_or_else(|| format!("non-UTF-8 path: {}", path.display()))
}

pub fn files(root: &Path, extension: &str) -> Result<(Vec<PathBuf>, Vec<Value>), String> {
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    if !root.exists() {
        return Ok((files, skipped));
    }
    for item in WalkDir::new(root).follow_links(false).sort_by_file_name() {
        let item = item.map_err(|e| format!("cannot scan {}: {e}", root.display()))?;
        if item.file_type().is_symlink() {
            skipped.push(json!({"file": name(root, item.path())?, "reason":"symbolic link"}));
        } else if item.file_type().is_file()
            && item.path().extension().is_some_and(|x| x == extension)
        {
            files.push(item.path().to_path_buf());
        }
    }
    Ok((files, skipped))
}

pub fn validate(
    root: &Path,
    reviewed: &Value,
    current: &Value,
    key_fields: &[&str],
) -> Result<Vec<Value>, String> {
    if reviewed.get("version") != Some(&json!(1))
        || reviewed.get("root") != Some(&json!(root.to_string_lossy()))
    {
        return Err("plan version or root does not match".into());
    }
    let list = reviewed
        .get("candidates")
        .and_then(Value::as_array)
        .ok_or("plan must contain a candidate list")?;
    let available = current["candidates"]
        .as_array()
        .ok_or("internal candidate list error")?;
    let mut selected = Vec::new();
    for candidate in list {
        let approved = candidate
            .get("approved")
            .and_then(Value::as_bool)
            .ok_or("every candidate must have a boolean approved field")?;
        if !approved {
            continue;
        }
        let same_key = |x: &&Value| {
            key_fields
                .iter()
                .all(|key| x.get(key) == candidate.get(key))
        };
        let actual = available
            .iter()
            .find(same_key)
            .ok_or("approved candidate is stale or modified")?;
        let mut actual = actual.clone();
        actual["approved"] = json!(true);
        if actual != *candidate {
            return Err("approved candidate is stale or modified".into());
        }
        if selected.iter().any(|x: &Value| {
            key_fields
                .iter()
                .all(|key| x.get(key) == candidate.get(key))
        }) {
            return Err("duplicate approved candidate".into());
        }
        selected.push(actual);
    }
    Ok(selected)
}

pub fn write_changes(changes: BTreeMap<PathBuf, Vec<u8>>) -> Result<(), String> {
    let mut staged = Vec::new();
    for (path, content) in changes {
        let parent = path.parent().ok_or("invalid target path")?;
        if path.is_symlink() {
            return Err(format!("refusing symbolic link: {}", path.display()));
        }
        let exists = path.exists();
        let mut tmp = tempfile::NamedTempFile::new_in(parent)
            .map_err(|e| format!("cannot stage {}: {e}", path.display()))?;
        tmp.write_all(&content)
            .map_err(|e| format!("cannot stage {}: {e}", path.display()))?;
        if exists {
            tmp.as_file()
                .set_permissions(
                    fs::metadata(&path)
                        .map_err(|e| e.to_string())?
                        .permissions(),
                )
                .map_err(|e| e.to_string())?;
        }
        staged.push((path, tmp, exists));
    }
    for (path, tmp, exists) in staged {
        let result = if exists {
            tmp.persist(&path)
        } else {
            tmp.persist_noclobber(&path)
        };
        result.map_err(|e| format!("cannot replace {}: {}", path.display(), e.error))?;
    }
    Ok(())
}
