use crate::util;
use regex::Regex;
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path};

pub(crate) fn quoted_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' if bytes.get(i + 1) == Some(&b'"') => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

pub(crate) fn line(text: &str, at: usize) -> usize {
    text.as_bytes()[..at]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}
pub(crate) fn chars(text: &str, at: usize) -> usize {
    text[..at].chars().count()
}
pub(crate) fn byte_at(text: &str, at: usize) -> Option<usize> {
    if at == text.chars().count() {
        Some(text.len())
    } else {
        text.char_indices().nth(at).map(|(i, _)| i)
    }
}

fn scan(text: &str, file: &str) -> (Vec<Value>, Vec<Value>) {
    let command = Regex::new(
        r"(?i)^(?P<prefix>_O_)?(?P<action>ENABLE|DISABLE)[ \t]+BUTTON(?:[ \t]*:C(?P<number>\d+))?",
    )
    .unwrap();
    let token = Regex::new(r"(?i)^:C(?:192|193)\b").unwrap();
    let variable = Regex::new(r"^(?:<>|\$)?[^\W\d]\w*$").unwrap();
    let star = Regex::new(r"^\*\s*;\s*").unwrap();
    let mut candidates = Vec::new();
    let mut skipped = Vec::new();
    let mut i = 0;
    let bytes = text.as_bytes();
    while i < bytes.len() {
        if bytes[i..].starts_with(b"//") {
            i = text[i..].find('\n').map_or(bytes.len(), |n| i + n);
            continue;
        }
        if bytes[i..].starts_with(b"/*") {
            match text[i + 2..].find("*/") {
                Some(n) => i += n + 4,
                None => {
                    skipped.push(json!({"file":file,"line":line(text,i),"reason":"unterminated block comment"}));
                    break;
                }
            }
            continue;
        }
        if bytes[i] == b'"' {
            match quoted_end(bytes, i) {
                Some(end) => i = end,
                None => {
                    skipped.push(
                        json!({"file":file,"line":line(text,i),"reason":"unterminated string"}),
                    );
                    break;
                }
            }
            continue;
        }
        let boundary = text[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || "_.$<>".contains(c)));
        let found = if boundary {
            command.captures(&text[i..])
        } else {
            None
        };
        let Some(found) = found else {
            if let Some(m) = token.find(&text[i..]) {
                skipped.push(json!({"file":file,"line":line(text,i),"reason":format!("unrecognized command spelling or syntax for {}",m.as_str())}));
                i += m.end();
            } else {
                i += text[i..].chars().next().unwrap().len_utf8();
            }
            continue;
        };
        let matched = found.get(0).unwrap();
        let end = i + matched.end();
        if text[end..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            i += text[i..].chars().next().unwrap().len_utf8();
            continue;
        }
        let action = found.name("action").unwrap().as_str().to_ascii_uppercase();
        let number = found.name("number").map(|m| m.as_str().to_owned());
        let start = i;
        i = end;
        while bytes.get(i).is_some_and(|b| *b == b' ' || *b == b'\t') {
            i += 1;
        }
        if bytes.get(i) != Some(&b'(') {
            skipped.push(
                json!({"file":file,"line":line(text,start),"reason":"unsupported command syntax"}),
            );
            continue;
        }
        i += 1;
        let argument_start = i;
        let mut depth = 1;
        while i < bytes.len() && depth > 0 {
            if bytes[i] == b'"' {
                match quoted_end(bytes, i) {
                    Some(end) => i = end,
                    None => break,
                }
            } else if bytes[i..].starts_with(b"//") || bytes[i..].starts_with(b"/*") {
                break;
            } else if bytes[i] == b'(' {
                depth += 1;
                i += 1;
            } else if bytes[i] == b')' {
                depth -= 1;
                i += 1;
            } else {
                i += text[i..].chars().next().unwrap().len_utf8();
            }
        }
        if depth != 0 {
            skipped.push(json!({"file":file,"line":line(text,start),"reason":"unterminated or commented argument"}));
            continue;
        }
        let original = &text[start..i];
        let argument = text[argument_start..i - 1].trim();
        let named = star.find(argument).and_then(|m| {
            let s = argument[m.end()..].trim();
            (s.starts_with('"') && quoted_end(s.as_bytes(), 0) == Some(s.len()))
                .then(|| format!("*; {s}"))
        });
        let (reason, target) = if number
            .as_deref()
            .is_some_and(|n| n != if action == "ENABLE" { "192" } else { "193" })
        {
            (Some("command name and numeric identifier disagree"), None)
        } else if number.is_none() && found.name("prefix").is_none() {
            (
                Some("bare spelling may be a project method; verify command identity"),
                None,
            )
        } else if original.contains(['\n', '\r']) {
            (Some("multiline call"), None)
        } else if variable.is_match(argument) {
            (None, Some(argument.to_owned()))
        } else if named.is_some() {
            (None, named)
        } else {
            (Some("dynamic, complex or unrecognized target"), None)
        };
        if let Some(reason) = reason {
            skipped.push(
                json!({"file":file,"line":line(text,start),"original":original,"reason":reason}),
            );
        } else {
            candidates.push(json!({"file":file,"line":line(text,start),"start":chars(text,start),"end":chars(text,i),
                "fileSha256":util::hash(bytes),"original":original,
                "replacement":format!("OBJECT SET ENABLED({}; {})",target.unwrap(),if action == "ENABLE" {"True"} else {"False"}),
                "approved":false}));
        }
    }
    (candidates, skipped)
}

pub fn plan(root: &Path) -> Result<Value, String> {
    let (paths, mut skipped) = util::files(root, "4dm")?;
    let mut candidates = Vec::new();
    for path in paths {
        let relative = util::name(root, &path)?;
        let text = fs::read_to_string(&path).map_err(|e| format!("cannot read {relative}: {e}"))?;
        let (found, rejected) = scan(&text, &relative);
        candidates.extend(found);
        skipped.extend(rejected);
    }
    Ok(
        json!({"version":1,"root":root.to_string_lossy(),"scopeWarning":"Legacy commands can affect all instances of a variable; OBJECT SET ENABLED affects the current form. Review every occurrence.","candidates":candidates,"skipped":skipped}),
    )
}

pub fn apply(root: &Path, reviewed: &Value) -> Result<Value, String> {
    let current = plan(root)?;
    let selected = util::validate(root, reviewed, &current, &["file", "start"])?;
    let mut groups: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for item in &selected {
        groups
            .entry(item["file"].as_str().unwrap().into())
            .or_default()
            .push(item.clone());
    }
    let mut changes = BTreeMap::new();
    for (relative, mut entries) in groups {
        let path = root.join(&relative);
        let mut text =
            fs::read_to_string(&path).map_err(|e| format!("cannot read {relative}: {e}"))?;
        if util::hash(text.as_bytes()) != entries[0]["fileSha256"] {
            return Err(format!("file changed since planning: {relative}"));
        }
        entries.sort_by_key(|x| std::cmp::Reverse(x["start"].as_u64().unwrap()));
        for item in entries {
            let start = byte_at(&text, item["start"].as_u64().unwrap() as usize)
                .ok_or("invalid candidate start")?;
            let end = byte_at(&text, item["end"].as_u64().unwrap() as usize)
                .ok_or("invalid candidate end")?;
            text.replace_range(start..end, item["replacement"].as_str().unwrap());
        }
        changes.insert(path, text.into_bytes());
    }
    let count = changes.len();
    util::write_changes(changes)?;
    Ok(
        json!({"applied":selected.len(),"files":count,"unapproved":reviewed["candidates"].as_array().unwrap().len()-selected.len()}),
    )
}
