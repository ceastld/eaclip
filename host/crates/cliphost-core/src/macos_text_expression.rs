//! The Windows expression runner can read the clipboard or fall back to RPC.
//! Compile only explicit operations on the provided input, even for samples.
use super::{field, too_large, tr, Value, LIMIT};
use std::borrow::Cow;

const KEYS: [&str; 3] = ["Expresstion", "Expression", "expresstion"];

fn unsupported() -> String {
    tr(
        "此表达式无法在本机运行。请使用 $={text}、$={list} 或 $$ 模板。不能读取剪贴板或执行代码。",
        "This expression is unavailable locally. Use $={text}, $={list} or a $$ template. Clipboard access and code execution are disabled.",
    )
    .into()
}

// The editor and the shared save path default to the original misspelled key.
// Canonicalize only the DTO or draft, leaving the stored rule and token intact.
pub(super) fn canonicalize(data: &mut Value) {
    if let Some(object) = data.as_object_mut() {
        for key in &KEYS[1..] {
            if let Some(value) = object.remove(*key) {
                object.insert(KEYS[0].into(), value);
            }
        }
    }
}

pub(super) struct Expression<'a>(Vec<Part<'a>>);

enum Part<'a> {
    Text,
    List,
    TrimQuotes,
    Literal(Cow<'a, str>),
}

impl<'a> Expression<'a> {
    pub(super) fn parse(data: &'a Value) -> Result<Self, String> {
        let mut keys = KEYS.into_iter().filter(|key| data.get(*key).is_some());
        let key = keys.next().ok_or_else(unsupported)?;
        if keys.next().is_some() {
            return Err(unsupported());
        }
        let expression = field(data, key)?;
        if let Some(body) = expression.strip_prefix("$=") {
            let part = match body.trim() {
                "{text}" => Part::Text,
                "{list}" => Part::List,
                body if crate::quicker_expression::trims_double_quotes(body) => Part::TrimQuotes,
                body => {
                    let value = serde_json::from_str::<Value>(body).map_err(|_| unsupported())?;
                    if !matches!(value, Value::Bool(_) | Value::Number(_) | Value::String(_)) {
                        return Err(unsupported());
                    }
                    let text =
                        crate::quicker_expression::text_result(value).map_err(|_| unsupported())?;
                    if text.contains('\0') {
                        return Err(unsupported());
                    }
                    Part::Literal(Cow::Owned(text))
                }
            };
            return Ok(Self(vec![part]));
        }

        let mut body = expression.strip_prefix("$$").ok_or_else(unsupported)?;
        let mut parts = Vec::new();
        while let Some(index) = body.find(['{', '}']) {
            if index > 0 {
                parts.push(Part::Literal(Cow::Borrowed(&body[..index])));
            }
            body = &body[index..];
            if let Some(rest) = body.strip_prefix("{text}") {
                parts.push(Part::Text);
                body = rest;
            } else if let Some(rest) = body.strip_prefix("{list}") {
                parts.push(Part::List);
                body = rest;
            } else {
                return Err(unsupported());
            }
        }
        if !body.is_empty() {
            parts.push(Part::Literal(Cow::Borrowed(body)));
        }
        Ok(Self(parts))
    }

    pub(super) fn needs_input(&self) -> bool {
        self.0.iter().any(|part| !matches!(part, Part::Literal(_)))
    }

    pub(super) fn apply(&self, input: &str) -> Result<String, String> {
        let mut output = String::new();
        let mut list = None;
        for part in &self.0 {
            let text: &str = match part {
                Part::Text => input,
                Part::TrimQuotes => input.trim_matches('"'),
                Part::Literal(text) => text,
                Part::List => {
                    // Cache even an empty list. Hundreds of repeated placeholders
                    // must not rescan 256 KiB of blank lines each time.
                    if list.is_none() {
                        let mut lines = String::new();
                        for line in input.split(['\r', '\n']).filter(|line| !line.is_empty()) {
                            if !lines.is_empty() {
                                append(&mut lines, "\r\n")?;
                            }
                            append(&mut lines, line)?;
                        }
                        list = Some(lines);
                    }
                    list.as_deref().unwrap_or_default()
                }
            };
            append(&mut output, text)?;
        }
        Ok(output)
    }
}

fn append(output: &mut String, text: &str) -> Result<(), String> {
    if text.len() > LIMIT - output.len() {
        return Err(too_large());
    }
    output.push_str(text);
    Ok(())
}
