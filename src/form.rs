use crate::util;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::Path,
};

fn nested_names(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if let Some(name) = map.get("name").and_then(Value::as_str) {
                out.push(name.into());
            }
            for value in map.values() {
                nested_names(value, out);
            }
        }
        Value::Array(values) => {
            for value in values {
                nested_names(value, out);
            }
        }
        _ => {}
    }
}

fn candidate(form: &Value, group: &str, members: &Value) -> Result<Value, String> {
    let pages = form["pages"]
        .as_array()
        .ok_or("invalid pages or editor groups")?;
    let groups = form["editor"]["groups"]
        .as_object()
        .ok_or("invalid pages or editor groups")?;
    if group.is_empty() {
        return Err("invalid group name or members".into());
    }
    let members = members.as_array().ok_or("invalid group name or members")?;
    let members: Vec<&str> = members
        .iter()
        .map(|x| x.as_str().filter(|x| !x.is_empty()))
        .collect::<Option<_>>()
        .ok_or("group must contain at least two named objects")?;
    if members.len() < 2 {
        return Err("group must contain at least two named objects".into());
    }
    let unique: HashSet<_> = members.iter().copied().collect();
    if unique.len() != members.len() {
        return Err("duplicate group members".into());
    }
    for (other, list) in groups {
        if other != group
            && list.as_array().is_some_and(|xs| {
                xs.iter()
                    .filter_map(Value::as_str)
                    .any(|s| unique.contains(s) || s == group)
            })
        {
            return Err("objects or replacement name belong to another group".into());
        }
    }
    let mut occurrences: BTreeMap<&str, Vec<(usize, &Value)>> =
        members.iter().map(|&name| (name, Vec::new())).collect();
    for (index, page) in pages.iter().enumerate() {
        if page.is_null() {
            continue;
        }
        let page = page.as_object().ok_or("invalid page")?;
        if let Some(objects) = page.get("objects") {
            let objects = objects.as_object().ok_or("invalid page objects")?;
            if objects.contains_key(group) {
                return Err("replacement group name already exists as an object".into());
            }
            for object in objects.values() {
                let mut names = Vec::new();
                nested_names(object, &mut names);
                if names.iter().any(|name| name == group) {
                    return Err("replacement group name already exists in an object".into());
                }
            }
            for &name in &members {
                if let Some(object) = objects.get(name) {
                    occurrences.get_mut(name).unwrap().push((index, object));
                }
            }
        }
    }
    if occurrences.values().any(|x| x.len() != 1) {
        return Err("missing or multiply defined group member".into());
    }
    let page_index = occurrences[members[0]][0].0;
    if occurrences.values().any(|x| x[0].0 != page_index) {
        return Err("group members span multiple pages".into());
    }
    let mut columns = Vec::new();
    let mut discarded = serde_json::Map::new();
    let mut bounds: Vec<(f64, f64, f64, f64)> = Vec::new();
    let behavior = [
        "method",
        "events",
        "dataSource",
        "selectionSource",
        "selectedItemsSource",
        "currentItemSource",
        "currentItemPositionSource",
        "rowStyleSource",
    ];
    let base = [
        "type",
        "top",
        "left",
        "width",
        "height",
        "columns",
        "scrollbarVertical",
    ];
    for &name in &members {
        let object = occurrences[name][0]
            .1
            .as_object()
            .ok_or(format!("{name}: not a list box"))?;
        if object.get("type").and_then(Value::as_str) != Some("listbox") {
            return Err(format!("{name}: not a list box"));
        }
        let cols = object
            .get("columns")
            .and_then(Value::as_array)
            .filter(|v| v.len() == 1 && v[0].is_object())
            .ok_or(format!("{name}: not a single-column list box"))?;
        if behavior.iter().any(|k| object.contains_key(*k)) {
            return Err(format!(
                "{name}: object-level behavior or data binding requires manual migration"
            ));
        }
        if object.get("selectionMode").is_some_and(|v| v != "single") {
            return Err(format!("{name}: selection mode requires manual migration"));
        }
        let number = |key| {
            object
                .get(key)
                .and_then(Value::as_f64)
                .filter(|x| x.is_finite())
        };
        let (top, left, width, height) = (
            number("top"),
            number("left"),
            number("width"),
            number("height"),
        );
        let (Some(top), Some(left), Some(width), Some(height)) = (top, left, width, height) else {
            return Err(format!("{name}: invalid geometry"));
        };
        if width <= 0.0 || height <= 0.0 {
            return Err(format!("{name}: invalid geometry"));
        }
        if bounds.iter().any(|&(t, l, w, h)| {
            left < l + w && l < left + width && top < t + h && t < top + height
        }) {
            return Err(format!(
                "{name}: overlapping group objects require manual migration"
            ));
        }
        let vertical = match object.get("scrollbarVertical") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(v)) => *v,
            Some(Value::Number(v)) => {
                v.as_f64()
                    .filter(|v| v.is_finite())
                    .ok_or(format!("{name}: unrecognized scrollbar setting"))?
                    != 0.0
            }
            Some(Value::String(v)) if ["hidden", "visible", "automatic"].contains(&v.as_str()) => {
                false
            }
            _ => return Err(format!("{name}: unrecognized scrollbar setting")),
        };
        let mut column = cols[0].clone();
        column["truncateMode"] = json!("none");
        column["width"] = if vertical {
            json!(0)
        } else {
            object["width"].clone()
        };
        columns.push(column);
        bounds.push((top, left, width, height));
        let mut extras: Vec<_> = object
            .keys()
            .filter(|k| !base.contains(&k.as_str()))
            .cloned()
            .collect();
        extras.sort();
        if !extras.is_empty() {
            discarded.insert(name.into(), json!(extras));
        }
    }
    let mut names = Vec::new();
    for column in &columns {
        if column
            .get("name")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            return Err("a column has no name".into());
        }
        nested_names(column, &mut names);
    }
    if names.iter().collect::<HashSet<_>>().len() != names.len() {
        return Err("duplicate column, header or footer names".into());
    }
    if let Some(order) = pages[page_index].get("entryOrder") {
        if !order.is_null() {
            let order = order.as_array().ok_or("invalid entry order")?;
            let order: Vec<&str> = order
                .iter()
                .map(Value::as_str)
                .collect::<Option<_>>()
                .ok_or("invalid entry order")?;
            let indexes: Vec<_> = order
                .iter()
                .enumerate()
                .filter_map(|(i, n)| unique.contains(n).then_some(i))
                .collect();
            if !indexes.is_empty()
                && (indexes.len() != members.len()
                    || indexes.iter().map(|&i| order[i]).collect::<HashSet<_>>() != unique
                    || indexes
                        .iter()
                        .enumerate()
                        .any(|(i, &v)| v != indexes[0] + i))
            {
                return Err("partial, duplicate or noncontiguous entry order".into());
            }
        }
    }
    let top = bounds.iter().map(|v| v.0).fold(f64::INFINITY, f64::min);
    let left = bounds.iter().map(|v| v.1).fold(f64::INFINITY, f64::min);
    let right = bounds
        .iter()
        .map(|v| v.1 + v.2)
        .fold(f64::NEG_INFINITY, f64::max);
    let bottom = bounds
        .iter()
        .map(|v| v.0 + v.3)
        .fold(f64::NEG_INFINITY, f64::max);
    if ![top, left, right, bottom, right - left, bottom - top]
        .iter()
        .all(|n| n.is_finite())
    {
        return Err("invalid combined geometry".into());
    }
    Ok(
        json!({"page":page_index,"members":members,"replacement":{"type":"listbox","top":top,"left":left,"width":right-left,"height":bottom-top,
        "selectionMode":"single","showHeaders":false,"resizingMode":"legacy","horizontalLineStroke":"transparent","scrollbarHorizontal":"hidden","columns":columns},
        "discardedProperties":discarded}),
    )
}

pub fn plan(root: &Path, log: Option<&Path>) -> Result<Value, String> {
    let mut candidates = Vec::new();
    let mut skipped = Vec::new();
    let mut forms = Vec::new();
    for subtree in ["Forms", "TableForms"] {
        let dir = root.join(subtree);
        let (paths, links) = util::files(&dir, "4DForm")?;
        for mut link in links {
            link["file"] = json!(format!("{subtree}/{}", link["file"].as_str().unwrap()));
            skipped.push(link);
        }
        for path in paths {
            let relative = util::name(root, &path)?;
            let raw = fs::read(&path).map_err(|e| format!("cannot read {relative}: {e}"))?;
            let form: Value =
                serde_json::from_slice(raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw))
                    .map_err(|e| format!("invalid {relative}: {e}"))?;
            if !form.is_object() {
                return Err(format!("{relative}: form must be a JSON object"));
            }
            forms.push(json!({"file":relative,"form":path.parent().and_then(Path::file_name).and_then(|n| n.to_str()).ok_or("invalid form path")?}));
            let Some(editor) = form.get("editor").filter(|v| !v.is_null()) else {
                continue;
            };
            if !editor.is_object() {
                skipped.push(json!({"file":relative,"reason":"invalid editor"}));
                continue;
            }
            let Some(groups) = editor.get("groups").filter(|v| !v.is_null()) else {
                continue;
            };
            let Some(groups) = groups.as_object() else {
                skipped.push(json!({"file":relative,"reason":"invalid editor groups"}));
                continue;
            };
            for (group, members) in groups {
                match candidate(&form, group, members) {
                    Ok(mut result) => {
                        result["file"] = json!(relative);
                        result["group"] = json!(group);
                        result["fileSha256"] = json!(util::hash(&raw));
                        result["approved"] = json!(false);
                        candidates.push(result);
                    }
                    Err(reason) => {
                        skipped.push(json!({"file":relative,"group":group,"reason":reason}))
                    }
                }
            }
        }
    }
    let mut diagnostics = Vec::new();
    let log_path = if let Some(path) = log {
        let path = path
            .canonicalize()
            .map_err(|e| format!("cannot resolve log: {e}"))?;
        let bytes = fs::read(&path).map_err(|e| format!("cannot read log: {e}"))?;
        let data: Value =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                .map_err(|e| format!("invalid log: {e}"))?;
        let messages = data
            .get("messages")
            .and_then(Value::as_array)
            .ok_or("conversion log must contain a messages array")?;
        for message in messages {
            if !message
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase()
                .contains("scrollable area")
            {
                continue;
            }
            let matches: Vec<Value> = candidates
                .iter()
                .filter(|c| {
                    Path::new(c["file"].as_str().unwrap())
                        .parent()
                        .and_then(Path::file_name)
                        .and_then(|x| x.to_str())
                        == message.get("form").and_then(Value::as_str)
                        && c["members"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|m| Some(m) == message.get("object"))
                })
                .map(|c| json!({"file":c["file"],"group":c["group"]}))
                .collect();
            diagnostics.push(json!({"diagnostic":message,"status":match matches.len() {0=>"no supported group",1=>"candidate",_=>"ambiguous"},"candidates":matches}));
        }
        Some(path.to_string_lossy().to_string())
    } else {
        None
    };
    Ok(
        json!({"version":1,"root":root.to_string_lossy(),"log":log_path,"reviewWarning":"Merging replaces list-box objects and can change behavior; verify bindings, references, styling and multi-window interaction.","formsScanned":forms,"candidates":candidates,"skipped":skipped,"diagnostics":diagnostics}),
    )
}

pub fn apply(root: &Path, reviewed: &Value) -> Result<Value, String> {
    let current = plan(root, None)?;
    let selected = util::validate(root, reviewed, &current, &["file", "group"])?;
    let mut groups: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for item in &selected {
        groups
            .entry(item["file"].as_str().unwrap().into())
            .or_default()
            .push(item.clone());
    }
    let mut changes = BTreeMap::new();
    for (relative, entries) in groups {
        let path = root.join(&relative);
        let raw = fs::read(&path).map_err(|e| format!("cannot read {relative}: {e}"))?;
        if util::hash(&raw) != entries[0]["fileSha256"] {
            return Err(format!("file changed since planning: {relative}"));
        }
        let bom = raw.starts_with(b"\xef\xbb\xbf");
        let mut form: Value =
            serde_json::from_slice(raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw))
                .map_err(|e| e.to_string())?;
        for entry in entries {
            let page = &mut form["pages"][entry["page"].as_u64().unwrap() as usize];
            let members = entry["members"].as_array().unwrap();
            for member in members {
                page["objects"]
                    .as_object_mut()
                    .unwrap()
                    .remove(member.as_str().unwrap());
            }
            page["objects"][entry["group"].as_str().unwrap()] = entry["replacement"].clone();
            if let Some(order) = page.get_mut("entryOrder").and_then(Value::as_array_mut) {
                let indexes: Vec<usize> = order
                    .iter()
                    .enumerate()
                    .filter_map(|(i, x)| members.contains(x).then_some(i))
                    .collect();
                if let Some(&first) = indexes.first() {
                    order.splice(first..=indexes[indexes.len() - 1], [entry["group"].clone()]);
                }
            }
            form["editor"]["groups"]
                .as_object_mut()
                .unwrap()
                .remove(entry["group"].as_str().unwrap());
        }
        let mut bytes = Vec::new();
        if bom {
            bytes.extend_from_slice(b"\xef\xbb\xbf");
        }
        let mut serialized = Vec::new();
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b"\t");
        form.serialize(&mut serde_json::Serializer::with_formatter(
            &mut serialized,
            formatter,
        ))
        .map_err(|e| e.to_string())?;
        serialized.push(b'\n');
        if raw.windows(2).any(|x| x == b"\r\n") {
            for b in serialized {
                if b == b'\n' {
                    bytes.push(b'\r');
                }
                bytes.push(b);
            }
        } else {
            bytes.extend(serialized);
        }
        changes.insert(path, bytes);
    }
    let count = changes.len();
    util::write_changes(changes)?;
    Ok(
        json!({"applied":selected.len(),"files":count,"unapproved":reviewed["candidates"].as_array().unwrap().len()-selected.len()}),
    )
}
