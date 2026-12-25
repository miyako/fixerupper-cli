use crate::{extra_forms, util};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

const MARKER: &str = "/* fixerupper-cli highlight-button v1 */";
const CSS: &str = "\n/* fixerupper-cli highlight-button v1 */\nbutton.highlight-button {\n  customBackgroundPicture: url(/RESOURCES/Images/library/highlight-button.svg);\n  focusable: false;\n  imageHugsTitle: false;\n  style: custom;\n  iconFrames: 4;\n  display: true;\n}\n";
const SVG: &[u8] = include_bytes!("../assets/highlight-button.svg");
const MESSAGES: [&str; 2] = [
    "'Background offset' 3D button style is not supported.",
    "Highlight buttons are unsupported and converted as invisible buttons. You may consider using 3D buttons instead.",
];

fn check_dir(path: &Path) -> Result<(), String> {
    if path.is_symlink() {
        return Err(format!("refusing symbolic link: {}", path.display()));
    }
    if path.exists() && !path.is_dir() {
        return Err(format!("not a directory: {}", path.display()));
    }
    Ok(())
}

pub fn run(root: &Path, log: &Path, apply: bool) -> Result<Value, String> {
    let project = root
        .parent()
        .ok_or("Sources directory has no project parent")?;
    if root.file_name().is_none_or(|x| x != "Sources")
        || project.file_name().is_none_or(|x| x != "Project")
    {
        return Err(
            "highlight-button requires a Project/Sources root to locate Resources safely".into(),
        );
    }
    let base = project.parent().ok_or("Project directory has no parent")?;
    let mut resource = base.to_path_buf();
    for part in ["Resources", "Images", "library"] {
        resource.push(part);
        check_dir(&resource)?;
    }
    let svg = resource.join("highlight-button.svg");
    if svg.is_symlink() {
        return Err("highlight SVG must not be a symbolic link".into());
    }
    let stylesheet = root.join("styleSheets.css");
    if stylesheet.is_symlink() {
        return Err("styleSheets.css must not be a symbolic link".into());
    }
    let raw_log = fs::read(log).map_err(|e| format!("cannot read log: {e}"))?;
    let data: Value =
        serde_json::from_slice(raw_log.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw_log))
            .map_err(|e| format!("invalid log: {e}"))?;
    let messages = data
        .get("messages")
        .and_then(Value::as_array)
        .ok_or("conversion log must contain a messages array")?;
    let mut all_files = Vec::new();
    let mut skipped = Vec::new();
    for subtree in ["Forms", "TableForms"] {
        let (paths, links) = util::files(&root.join(subtree), "4DForm")?;
        all_files.extend(paths);
        for mut link in links {
            link["file"] = json!(format!("{subtree}/{}", link["file"].as_str().unwrap()));
            skipped.push(link);
        }
    }
    let mut docs: BTreeMap<PathBuf, (Vec<u8>, Value)> = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    let mut supported = 0usize;
    for message in messages {
        if !message
            .get("message")
            .and_then(Value::as_str)
            .is_some_and(|s| MESSAGES.contains(&s))
        {
            continue;
        }
        let (Some(form), Some(object)) = (
            message.get("form").and_then(Value::as_str),
            message.get("object").and_then(Value::as_str),
        ) else {
            skipped.push(json!({"diagnostic":message,"reason":"missing form or object"}));
            continue;
        };
        let table = match message.get("table") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(Value::Number(n)) => Some(n.to_string()),
            _ => {
                skipped.push(json!({"diagnostic":message,"reason":"invalid table identifier"}));
                continue;
            }
        };
        let matches: Vec<_> = all_files
            .iter()
            .filter(|path| {
                let Ok(relative) = path.strip_prefix(root) else {
                    return false;
                };
                let parts: Vec<_> = relative
                    .components()
                    .map(|x| x.as_os_str().to_string_lossy())
                    .collect();
                match &table {
                    None => {
                        parts.len() == 3
                            && parts[0] == "Forms"
                            && parts[1] == form
                            && parts[2] == "form.4DForm"
                    }
                    Some(table) => {
                        parts.len() == 4
                            && parts[0] == "TableForms"
                            && parts[1] == table.as_str()
                            && parts[2] == form
                            && parts[3] == "form.4DForm"
                    }
                }
            })
            .collect();
        if matches.len() != 1 {
            skipped.push(json!({"diagnostic":message,"reason":if matches.is_empty() {"form not found"} else {"ambiguous form"}}));
            continue;
        }
        let path = (*matches[0]).clone();
        let relative = util::name(root, &path)?;
        if !seen.insert((relative.clone(), object.to_string())) {
            continue;
        }
        if !docs.contains_key(&path) {
            let raw = fs::read(&path).map_err(|e| format!("cannot read {relative}: {e}"))?;
            let form: Value =
                serde_json::from_slice(raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw))
                    .map_err(|e| format!("invalid {relative}: {e}"))?;
            docs.insert(path.clone(), (raw, form));
        }
        let (_, form) = docs.get_mut(&path).unwrap();
        let Some(pages) = form.get_mut("pages").and_then(Value::as_array_mut) else {
            skipped.push(json!({"diagnostic":message,"reason":"invalid pages"}));
            continue;
        };
        let found: Vec<_> = pages
            .iter()
            .enumerate()
            .filter_map(|(i, page)| {
                page.get("objects")
                    .and_then(Value::as_object)
                    .filter(|map| map.contains_key(object))
                    .map(|_| i)
            })
            .collect();
        if found.len() != 1 {
            skipped.push(json!({"diagnostic":message,"reason":if found.is_empty() {"object not found"} else {"object on multiple pages"}}));
            continue;
        }
        let page = found[0];
        let Some(item) = pages[page]["objects"][object].as_object_mut() else {
            skipped.push(json!({"diagnostic":message,"reason":"invalid object"}));
            continue;
        };
        if item.get("type").and_then(Value::as_str) != Some("button") {
            skipped.push(json!({"diagnostic":message,"reason":"object is not a button"}));
            continue;
        }
        let class = match item.get("class") {
            None | Some(Value::Null) => "",
            Some(Value::String(s)) => s,
            _ => {
                skipped.push(json!({"diagnostic":message,"reason":"non-string class"}));
                continue;
            }
        };
        let mut classes: Vec<String> = class.split_whitespace().map(str::to_owned).collect();
        if !classes.iter().any(|c| c == "highlight-button") {
            classes.push("highlight-button".into());
        }
        supported += 1;
        let mut removed = serde_json::Map::new();
        for key in [
            "customBackgroundPicture",
            "focusable",
            "imageHugsTitle",
            "style",
            "iconFrames",
            "display",
        ] {
            if let Some(value) = item.remove(key) {
                removed.insert(key.into(), value);
            }
        }
        let class = classes.join(" ");
        if item.get("class").and_then(Value::as_str) == Some(&class) && removed.is_empty() {
            continue;
        }
        item.insert("class".into(), json!(class));
        candidates.push(
            json!({"file":relative,"page":page,"object":object,"discardedProperties":removed}),
        );
    }
    let mut changes = BTreeMap::new();
    let mut hashes = BTreeMap::new();
    for (path, (raw, form)) in docs {
        let relative = util::name(root, &path)?;
        if candidates.iter().any(|item| item["file"] == relative) {
            hashes.insert(path.clone(), util::hash(&raw));
            changes.insert(path, extra_forms::render(&form, &raw)?);
        }
    }
    let mut support_files = Vec::new();
    if supported > 0 {
        let existing_svg = if svg.exists() {
            Some(fs::read(&svg).map_err(|e| format!("cannot read highlight SVG: {e}"))?)
        } else {
            None
        };
        if existing_svg.as_deref().is_some_and(|bytes| bytes != SVG) {
            return Err("existing highlight-button.svg differs from the bundled asset".into());
        }
        if existing_svg.is_none() {
            support_files.push("Resources/Images/library/highlight-button.svg");
            changes.insert(svg.clone(), SVG.to_vec());
        } else if let Some(raw) = &existing_svg {
            hashes.insert(svg.clone(), util::hash(raw));
        }
        let existing_css = if stylesheet.exists() {
            Some(fs::read(&stylesheet).map_err(|e| format!("cannot read stylesheet: {e}"))?)
        } else {
            None
        };
        let text = std::str::from_utf8(existing_css.as_deref().unwrap_or_default())
            .map_err(|e| format!("stylesheet must be UTF-8: {e}"))?;
        if !text.contains(MARKER) {
            if text.contains(".highlight-button") {
                return Err("existing highlight-button stylesheet rules need manual review".into());
            }
            if let Some(raw) = &existing_css {
                hashes.insert(stylesheet.clone(), util::hash(raw));
            }
            support_files.push("Project/Sources/styleSheets.css");
            changes.insert(stylesheet, format!("{text}{CSS}").into_bytes());
        } else if !text.contains(CSS.trim()) {
            return Err("managed highlight-button stylesheet block was modified".into());
        } else if let Some(raw) = &existing_css {
            hashes.insert(stylesheet, util::hash(raw));
        }
    }
    let count = changes.len();
    if apply {
        for (path, hash) in &hashes {
            if util::hash(
                &fs::read(path).map_err(|e| format!("cannot re-read {}: {e}", path.display()))?,
            ) != *hash
            {
                return Err(format!("file changed during planning: {}", path.display()));
            }
        }
        if changes.contains_key(&svg) {
            fs::create_dir_all(&resource)
                .map_err(|e| format!("cannot create resource directory: {e}"))?;
        }
        util::write_changes(changes)?;
    }
    Ok(
        json!({"version":1,"root":root.to_string_lossy(),"candidates":candidates,"skipped":skipped,"supportFiles":support_files,
        "applied":if apply {candidates.len()} else {0},"files":if apply {count} else {0},
        "warning":"Review removed properties and test visual states and behavior in 4D."}),
    )
}
