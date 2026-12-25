use crate::util;
use quick_xml::{
    events::{BytesStart, Event},
    Reader, Writer,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::Path,
};

type Attributes = Vec<(Vec<u8>, Vec<u8>)>;

fn attrs(start: &BytesStart<'_>) -> Result<Attributes, String> {
    start
        .attributes()
        .map(|attribute| {
            let attribute = attribute.map_err(|e| format!("invalid XML attribute: {e}"))?;
            Ok((
                attribute.key.as_ref().to_vec(),
                attribute.value.into_owned(),
            ))
        })
        .collect()
}

fn value<'a>(attributes: &'a [(Vec<u8>, Vec<u8>)], key: &[u8]) -> Option<&'a [u8]> {
    attributes
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_slice())
}

fn readable(value: Option<&[u8]>) -> String {
    value
        .map(|v| String::from_utf8_lossy(v).to_string())
        .unwrap_or_default()
}

pub fn run(root: &Path, apply: bool) -> Result<Value, String> {
    let path = root.join("catalog.4DCatalog");
    if path.is_symlink() {
        return Err("catalog.4DCatalog must not be a symbolic link".into());
    }
    let raw = fs::read(&path).map_err(|e| format!("cannot read catalog.4DCatalog: {e}"))?;
    std::str::from_utf8(&raw).map_err(|e| format!("catalog must be UTF-8: {e}"))?;
    let mut reader = Reader::from_reader(raw.as_slice());
    reader.config_mut().check_end_names = true;
    let mut events = Vec::new();
    let mut stack: Vec<Vec<u8>> = Vec::new();
    let mut field: Option<(usize, String, String)> = None;
    let mut table = String::new();
    let mut updates = Vec::new();
    let mut skipped = Vec::new();
    let mut seen = HashSet::new();
    let mut roots = 0usize;
    loop {
        let event = reader
            .read_event()
            .map_err(|e| format!("invalid catalog XML: {e}"))?;
        let eof = matches!(event, Event::Eof);
        match &event {
            Event::Start(start) | Event::Empty(start) => {
                let name = start.name().as_ref().to_vec();
                let attributes = attrs(start)?;
                let empty = matches!(event, Event::Empty(_));
                if stack.is_empty() {
                    roots += 1;
                    if name != b"base" {
                        return Err("catalog root must be base".into());
                    }
                }
                if stack.as_slice() == [b"base".to_vec()] && name == b"table" {
                    table = readable(value(&attributes, b"name"));
                }
                if stack.as_slice() == [b"base".to_vec(), b"table".to_vec()]
                    && name == b"field"
                    && !empty
                {
                    field = Some((
                        events.len(),
                        table.clone(),
                        readable(value(&attributes, b"name")),
                    ));
                }
                if stack.as_slice() == [b"base".to_vec(), b"table".to_vec(), b"field".to_vec()]
                    && name == b"field_extra"
                {
                    if let Some((index, table, field_name)) = &field {
                        match value(&attributes, b"mandatory") {
                            Some(b"true") => {
                                if !seen.insert(*index) { return Err(format!("multiple mandatory field_extra elements for {table}.{field_name}")); }
                                updates.push((*index, table.clone(), field_name.clone()));
                            }
                            None | Some(b"false") => {}
                            Some(_) => skipped.push(json!({"table":table,"field":field_name,"reason":"unrecognized mandatory attribute"})),
                        }
                    }
                }
                if !empty {
                    stack.push(name);
                }
            }
            Event::End(end) => {
                let name = end.name().as_ref().to_vec();
                if stack.pop().as_deref() != Some(name.as_slice()) {
                    return Err("invalid XML nesting".into());
                }
                if name == b"field" && stack.as_slice() == [b"base".to_vec(), b"table".to_vec()] {
                    field = None;
                }
            }
            _ => {}
        }
        if eof {
            break;
        }
        events.push(event.into_owned());
    }
    if roots != 1 || !stack.is_empty() {
        return Err("catalog must contain one complete base element".into());
    }
    let mut candidates = Vec::new();
    for (index, table, field) in updates {
        let Event::Start(start) = &events[index] else {
            return Err("invalid field element".into());
        };
        let attributes = attrs(start)?;
        let old_not_null = value(&attributes, b"not_null");
        let old_never_null = value(&attributes, b"never_null");
        if old_not_null == Some(b"true") && old_never_null == Some(b"false") {
            continue;
        }
        candidates.push(json!({"table":table,"field":field,"previousNotNull":old_not_null.map(|v| String::from_utf8_lossy(v).to_string()),
            "previousNeverNull":old_never_null.map(|v| String::from_utf8_lossy(v).to_string())}));
        let mut replacement = BytesStart::new("field");
        for (key, val) in &attributes {
            if key != b"not_null" && key != b"never_null" {
                replacement.push_attribute((key.as_slice(), val.as_slice()));
            }
        }
        replacement.push_attribute(("not_null", "true"));
        replacement.push_attribute(("never_null", "false"));
        events[index] = Event::Start(replacement.into_owned());
    }
    if apply && !candidates.is_empty() {
        let mut writer = Writer::new(Vec::new());
        for event in events {
            writer
                .write_event(event)
                .map_err(|e| format!("cannot write XML: {e}"))?;
        }
        if util::hash(&fs::read(&path).map_err(|e| format!("cannot re-read catalog: {e}"))?)
            != util::hash(&raw)
        {
            return Err("catalog changed during planning".into());
        }
        let mut output = writer.into_inner();
        if raw.starts_with(b"\xef\xbb\xbf") && !output.starts_with(b"\xef\xbb\xbf") {
            output.splice(0..0, b"\xef\xbb\xbf".iter().copied());
        }
        util::write_changes(BTreeMap::from([(path, output)]))?;
    }
    Ok(
        json!({"version":1,"root":root.to_string_lossy(),"file":"catalog.4DCatalog","fileSha256":util::hash(&raw),
        "candidates":candidates,"skipped":skipped,"applied":if apply {candidates.len()} else {0},
        "warning":"Review database constraints and existing data; restart 4D after applying. The isolated-copy confirmation is not independently verified."}),
    )
}
