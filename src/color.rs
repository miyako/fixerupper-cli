use crate::{button, util};
use regex::Regex;
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path};

struct Expression<'a> {
    text: &'a str,
    at: usize,
    depth: usize,
}

impl Expression<'_> {
    fn spaces(&mut self) {
        while self
            .text
            .as_bytes()
            .get(self.at)
            .is_some_and(|c| c.is_ascii_whitespace())
        {
            self.at += 1;
        }
    }
    fn take(&mut self, byte: u8) -> bool {
        self.spaces();
        if self.text.as_bytes().get(self.at) == Some(&byte) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn sum(&mut self) -> Option<i64> {
        let mut result = self.product()?;
        loop {
            if self.take(b'+') {
                result = result.checked_add(self.product()?)?;
            } else if self.take(b'-') {
                result = result.checked_sub(self.product()?)?;
            } else {
                return Some(result);
            }
        }
    }
    fn product(&mut self) -> Option<i64> {
        let mut result = self.atom()?;
        while self.take(b'*') {
            result = result.checked_mul(self.atom()?)?;
        }
        Some(result)
    }
    fn atom(&mut self) -> Option<i64> {
        self.spaces();
        self.depth += 1;
        if self.depth > 32 {
            return None;
        }
        let result = if self.take(b'-') {
            self.atom()?.checked_neg()?
        } else if self.take(b'+') {
            self.atom()?
        } else if self.take(b'(') {
            let value = self.sum()?;
            if !self.take(b')') {
                return None;
            }
            value
        } else {
            self.spaces();
            let rest = &self.text[self.at..];
            let hex = Regex::new(r"(?i)^0x[0-9a-f]+").unwrap();
            let number = Regex::new(r"^\d+").unwrap();
            let constant = Regex::new(r"(?i)^(dark[ \t]+blue|dark[ \t]+brown|dark[ \t]+green|dark[ \t]+grey|light[ \t]+blue|light[ \t]+grey|white|yellow|orange|red|purple|blue|green|brown|grey|black)(?:[ \t]*:K11:(\d+))?").unwrap();
            if let Some(m) = hex.find(rest) {
                self.at += m.end();
                i64::from_str_radix(&m.as_str()[2..], 16).ok()?
            } else if let Some(m) = number.find(rest) {
                self.at += m.end();
                m.as_str().parse().ok()?
            } else if let Some(caps) = constant.captures(rest) {
                let names = [
                    "white",
                    "yellow",
                    "orange",
                    "red",
                    "purple",
                    "dark blue",
                    "blue",
                    "light blue",
                    "green",
                    "dark green",
                    "dark brown",
                    "dark grey",
                    "light grey",
                    "brown",
                    "grey",
                    "black",
                ];
                let name = caps[1]
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_ascii_lowercase();
                let value = names.iter().position(|v| *v == name)? as i64;
                if caps
                    .get(2)
                    .is_some_and(|n| n.as_str().parse::<i64>().ok() != Some(value + 1))
                {
                    return None;
                }
                self.at += caps.get(0)?.end();
                value
            } else {
                return None;
            }
        };
        self.depth -= 1;
        Some(result)
    }
}

fn evaluate(text: &str) -> Option<u16> {
    let mut expression = Expression {
        text,
        at: 0,
        depth: 0,
    };
    let value = expression.sum()?;
    expression.spaces();
    if expression.at != text.len() || !(-65535..=0).contains(&value) {
        return None;
    }
    Some((-value) as u16)
}

fn palette(path: &Path) -> Result<(Vec<String>, String), String> {
    let raw = fs::read(path).map_err(|e| format!("cannot read palette: {e}"))?;
    let data: Value = serde_json::from_slice(raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw))
        .map_err(|e| format!("invalid palette JSON: {e}"))?;
    let values = data
        .get("indexed")
        .and_then(Value::as_array)
        .filter(|v| v.len() == 256)
        .ok_or("palette must have exactly 256 indexed colors")?;
    let rgb = Regex::new(r"(?i)^rgb\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})\s*\)$").unwrap();
    let mut colors = Vec::new();
    for item in values {
        let value = item.as_str().ok_or("palette colors must be RGB strings")?;
        let captures = rgb
            .captures(value)
            .ok_or("palette colors must use rgb(r,g,b)")?;
        if (1..=3).any(|i| !captures[i].parse::<u16>().is_ok_and(|n| n <= 255)) {
            return Err("palette RGB component exceeds 255".into());
        }
        colors.push(value.to_string());
    }
    Ok((colors, util::hash(&raw)))
}

fn scan(text: &str, file: &str, colors: &[String], palette_hash: &str) -> (Vec<Value>, Vec<Value>) {
    let command =
        Regex::new(r"(?i)^(?:_O_)?OBJECT[ \t]+SET[ \t]+COLOR(?:[ \t]*:C(?P<id>\d+))?").unwrap();
    let token = Regex::new(r"(?i)^:C271\b").unwrap();
    let variable = Regex::new(r"^(?:<>|\$)?[^\W\d]\w*$").unwrap();
    let mut candidates = Vec::new();
    let mut skipped = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"//") {
            i = text[i..].find('\n').map_or(bytes.len(), |n| i + n);
            continue;
        }
        if bytes[i..].starts_with(b"/*") {
            match text[i + 2..].find("*/") {
                Some(n) => i += n + 4,
                None => {
                    skipped.push(json!({"file":file,"line":button::line(text,i),"reason":"unterminated block comment"}));
                    break;
                }
            }
            continue;
        }
        if bytes[i] == b'"' {
            match button::quoted_end(bytes, i) {
                Some(end) => i = end,
                None => {
                    skipped.push(json!({"file":file,"line":button::line(text,i),"reason":"unterminated string"}));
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
                skipped.push(json!({"file":file,"line":button::line(text,i),"reason":"unrecognized command spelling or syntax for :C271"}));
                i += m.end();
            } else {
                i += text[i..].chars().next().unwrap().len_utf8();
            }
            continue;
        };
        let end = i + found.get(0).unwrap().end();
        if text[end..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            i += text[i..].chars().next().unwrap().len_utf8();
            continue;
        }
        let wrong_id = found.name("id").is_some_and(|m| m.as_str() != "271");
        let start = i;
        i = end;
        while bytes.get(i).is_some_and(|b| *b == b' ' || *b == b'\t') {
            i += 1;
        }
        if bytes.get(i) != Some(&b'(') {
            skipped.push(json!({"file":file,"line":button::line(text,start),"reason":"unsupported command syntax"}));
            continue;
        }
        i += 1;
        let mut argument_start = i;
        let mut args = Vec::new();
        let mut depth = 1;
        while i < bytes.len() && depth > 0 {
            if bytes[i] == b'"' {
                match button::quoted_end(bytes, i) {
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
                if depth == 0 {
                    args.push(text[argument_start..i].trim());
                }
                i += 1;
            } else if bytes[i] == b';' && depth == 1 {
                args.push(text[argument_start..i].trim());
                i += 1;
                argument_start = i;
            } else {
                i += text[i..].chars().next().unwrap().len_utf8();
            }
        }
        if depth != 0 {
            skipped.push(json!({"file":file,"line":button::line(text,start),"reason":"unterminated or commented argument"}));
            continue;
        }
        let original = &text[start..i];
        let reason = if wrong_id {
            Some("command name and numeric identifier disagree")
        } else if original.contains(['\n', '\r']) {
            Some("multiline call")
        } else {
            None
        };
        let (target, expressions): (Option<String>, &[&str]) = if args.first() == Some(&"*")
            && args.len() >= 3
        {
            let name = args[1];
            if name.starts_with('"') && button::quoted_end(name.as_bytes(), 0) == Some(name.len()) {
                (Some(format!("*; {name}")), &args[2..])
            } else {
                (None, &[])
            }
        } else if args.len() >= 2 && variable.is_match(args[0]) {
            (Some(args[0].to_owned()), &args[1..])
        } else {
            (None, &[])
        };
        let parsed: Option<Vec<_>> = expressions.iter().map(|arg| evaluate(arg)).collect();
        let problem = reason
            .or_else(|| {
                if target.is_none() || !(1..=2).contains(&expressions.len()) {
                    Some("dynamic, complex or unrecognized target or argument count")
                } else {
                    None
                }
            })
            .or_else(|| {
                if parsed.is_none() {
                    Some("unsupported or nonconstant color expression")
                } else {
                    None
                }
            });
        if let Some(problem) = problem {
            skipped.push(json!({"file":file,"line":button::line(text,start),"original":original,"reason":problem}));
            continue;
        }
        let values = parsed.unwrap();
        let foreground = (values[0] & 255) as usize;
        let background = (values[0] >> 8) as usize;
        if values.len() == 2 && (values[1] & 255) as usize != foreground {
            skipped.push(json!({"file":file,"line":button::line(text,start),"original":original,"reason":"alternate foreground color cannot be represented by OBJECT SET RGB COLORS"}));
            continue;
        }
        let alt = values
            .get(1)
            .map(|v| format!("; \"{}\"", colors[(v >> 8) as usize]))
            .unwrap_or_default();
        candidates.push(json!({"file":file,"line":button::line(text,start),"start":button::chars(text,start),"end":button::chars(text,i),
            "fileSha256":util::hash(bytes),"paletteSha256":palette_hash,"original":original,
            "replacement":format!("OBJECT SET RGB COLORS({}; \"{}\"; \"{}\"{})",target.unwrap(),colors[foreground],colors[background],alt),
            "approved":false}));
    }
    (candidates, skipped)
}

pub fn plan(root: &Path, palette_path: &Path) -> Result<Value, String> {
    let (colors, palette_hash) = palette(palette_path)?;
    let (paths, mut skipped) = util::files(root, "4dm")?;
    let mut candidates = Vec::new();
    for path in paths {
        let relative = util::name(root, &path)?;
        let text = fs::read_to_string(&path).map_err(|e| format!("cannot read {relative}: {e}"))?;
        let (found, rejected) = scan(&text, &relative, &colors, &palette_hash);
        candidates.extend(found);
        skipped.extend(rejected);
    }
    Ok(
        json!({"version":1,"root":root.to_string_lossy(),"paletteSha256":palette_hash,"candidates":candidates,"skipped":skipped,
        "scopeWarning":"Review target scope and colors; unsupported expressions and alternating foreground changes require manual migration."}),
    )
}

pub fn apply(root: &Path, palette_path: &Path, reviewed: &Value) -> Result<Value, String> {
    let current = plan(root, palette_path)?;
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
            let start = button::byte_at(&text, item["start"].as_u64().unwrap() as usize)
                .ok_or("invalid start")?;
            let end = button::byte_at(&text, item["end"].as_u64().unwrap() as usize)
                .ok_or("invalid end")?;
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
