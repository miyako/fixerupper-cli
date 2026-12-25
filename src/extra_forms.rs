use crate::util;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::Path,
};

const CSS_MARKER: &str = "/* fixerupper-cli dark-mode v1 */";
const CSS: &str = "\n/* fixerupper-cli dark-mode v1 */\n@media (prefers-color-scheme: light) {\n  input.normal { stroke: automatic; fill: automatic; }\n  text.normal { stroke: automatic; fill: automatic; }\n  rectangle.normal { stroke: automatic; fill: automatic; }\n  line.normal { stroke: automatic; fill: automatic; }\n}\n@media (prefers-color-scheme: dark) {\n  input.normal { stroke: automatic; fill: automatic; }\n  text.normal { stroke: automatic; fill: automatic; }\n  rectangle.normal { stroke: automatic; fill: automatic; }\n  line.normal { stroke: automatic; fill: automatic; }\n}\n";

pub fn render(form: &Value, raw: &[u8]) -> Result<Vec<u8>, String> {
    let mut serialized = Vec::new();
    if raw.starts_with(b"\xef\xbb\xbf") {
        serialized.extend_from_slice(b"\xef\xbb\xbf");
    }
    let mut body = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"\t");
    form.serialize(&mut serde_json::Serializer::with_formatter(
        &mut body, formatter,
    ))
    .map_err(|e| e.to_string())?;
    body.push(b'\n');
    if raw.windows(2).any(|x| x == b"\r\n") {
        for b in body {
            if b == b'\n' {
                serialized.push(b'\r');
            }
            serialized.push(b);
        }
    } else {
        serialized.extend(body);
    }
    Ok(serialized)
}

pub fn run(root: &Path, apply: bool, dark: bool) -> Result<Value, String> {
    let mut changes = BTreeMap::new();
    let mut hashes = BTreeMap::new();
    let mut candidates = Vec::new();
    let mut skipped = Vec::new();
    for subtree in ["Forms", "TableForms"] {
        let (paths, links) = util::files(&root.join(subtree), "4DForm")?;
        for mut link in links {
            link["file"] = json!(format!("{subtree}/{}", link["file"].as_str().unwrap()));
            skipped.push(link);
        }
        for path in paths {
            let relative = util::name(root, &path)?;
            let raw = fs::read(&path).map_err(|e| format!("cannot read {relative}: {e}"))?;
            let mut form: Value =
                serde_json::from_slice(raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw))
                    .map_err(|e| format!("invalid {relative}: {e}"))?;
            let Some(pages) = form.get_mut("pages").and_then(Value::as_array_mut) else {
                skipped.push(json!({"file":relative,"reason":"invalid pages"}));
                continue;
            };
            let mut modified = false;
            for (page_number, page) in pages.iter_mut().enumerate() {
                if page.is_null() {
                    continue;
                }
                let Some(objects) = page.get_mut("objects").and_then(Value::as_object_mut) else {
                    skipped.push(json!({"file":relative,"page":page_number,"reason":"invalid or missing objects"}));
                    continue;
                };
                if dark {
                    for (name, object) in objects.iter_mut() {
                        let Some(map) = object.as_object_mut() else {
                            continue;
                        };
                        let object_type = map.get("type").and_then(Value::as_str).unwrap_or("");
                        let color = |key| {
                            map.get(key)
                                .filter(|v| !v.is_null())
                                .and_then(Value::as_str)
                        };
                        let matches = match object_type {
                            "button" | "text" | "input" => color("stroke") == Some("#000000"),
                            "line" => {
                                map.get("stroke").is_none_or(Value::is_null)
                                    || color("stroke") == Some("#FFFFFF")
                            }
                            "rectangle" => {
                                map.get("fill").is_none_or(Value::is_null)
                                    || color("fill") == Some("#FFFFFF")
                            }
                            _ => false,
                        };
                        if !matches {
                            continue;
                        }
                        let classes = match map.get("class") {
                            None | Some(Value::Null) => "",
                            Some(Value::String(value)) => value,
                            _ => {
                                skipped.push(json!({"file":relative,"page":page_number,"object":name,"reason":"non-string class"}));
                                continue;
                            }
                        };
                        let mut classes: Vec<String> =
                            classes.split_whitespace().map(str::to_owned).collect();
                        let already = classes.iter().any(|c| c == "normal");
                        if already && !map.contains_key("stroke") && !map.contains_key("fill") {
                            continue;
                        }
                        if !already {
                            classes.push("normal".into());
                        }
                        candidates.push(json!({"file":relative,"page":page_number,"object":name,"removedStroke":map.get("stroke"),"removedFill":map.get("fill")}));
                        map.remove("stroke");
                        map.remove("fill");
                        map.insert("class".into(), json!(classes.join(" ")));
                        modified = true;
                    }
                } else {
                    let radios: Vec<String> = objects
                        .iter()
                        .filter(|(_, x)| x.get("type").and_then(Value::as_str) == Some("radio"))
                        .map(|(name, _)| name.clone())
                        .collect();
                    if radios.len() < 2 {
                        continue;
                    }
                    let prefixes: Option<Vec<char>> = radios
                        .iter()
                        .map(|name| {
                            objects[name]
                                .get("dataSource")
                                .and_then(Value::as_str)
                                .and_then(|s| s.chars().next())
                        })
                        .collect();
                    let Some(prefixes) = prefixes else {
                        skipped.push(json!({"file":relative,"page":page_number,"reason":"radio data source missing or invalid"}));
                        continue;
                    };
                    let unique: HashSet<char> = prefixes.iter().copied().collect();
                    if unique.len() != 1 || !prefixes[0].is_alphabetic() {
                        skipped.push(json!({"file":relative,"page":page_number,"reason":"radio sources have ambiguous prefixes"}));
                        continue;
                    }
                    let group = prefixes[0].to_string();
                    if radios.iter().any(|name| {
                        objects[name]
                            .get("radioGroup")
                            .is_some_and(|v| !v.is_null() && v.as_str() != Some(&group))
                    }) {
                        skipped.push(json!({"file":relative,"page":page_number,"reason":"existing radio group conflicts"}));
                        continue;
                    }
                    let changed: Vec<_> = radios
                        .iter()
                        .filter(|name| {
                            objects[*name].get("radioGroup").and_then(Value::as_str) != Some(&group)
                        })
                        .cloned()
                        .collect();
                    if changed.is_empty() {
                        continue;
                    }
                    for name in &changed {
                        objects[name]["radioGroup"] = json!(group);
                    }
                    candidates.push(json!({"file":relative,"page":page_number,"objects":changed,"radioGroup":group}));
                    modified = true;
                }
            }
            if modified {
                hashes.insert(path.clone(), util::hash(&raw));
                changes.insert(path, render(&form, &raw)?);
            }
        }
    }
    if dark && !changes.is_empty() {
        let stylesheet = root.join("styleSheets.css");
        if stylesheet.is_symlink() {
            return Err("styleSheets.css must not be a symbolic link".into());
        }
        let raw = if stylesheet.exists() {
            Some(fs::read(&stylesheet).map_err(|e| format!("cannot read stylesheet: {e}"))?)
        } else {
            None
        };
        let text = std::str::from_utf8(raw.as_deref().unwrap_or_default())
            .map_err(|e| format!("stylesheet must be UTF-8: {e}"))?;
        if !text.contains(CSS_MARKER) {
            if text.contains(".normal") {
                return Err("existing .normal stylesheet rules need manual review".into());
            }
            let mut css = text.to_string();
            css.push_str(CSS);
            if let Some(raw) = &raw {
                hashes.insert(stylesheet.clone(), util::hash(raw));
            }
            changes.insert(stylesheet, css.into_bytes());
        } else if !text.contains(CSS.trim()) {
            return Err("managed dark-mode stylesheet block was modified".into());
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
        util::write_changes(changes)?;
    }
    Ok(
        json!({"version":1,"root":root.to_string_lossy(),"candidates":candidates,"skipped":skipped,
        "applied":if apply {candidates.len()} else {0},"files":if apply {count} else {0},
        "warning":if dark {"Review removed colors and test light and dark modes in 4D."} else {"Grouping is a same-first-character heuristic, not proof of intended radio groups; test affected forms."}}),
    )
}
