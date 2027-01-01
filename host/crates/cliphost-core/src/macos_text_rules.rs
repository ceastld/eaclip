//! Restricted local operations for the Mac manager and history/favorite menus.
//! No call to the general dispatcher: even a future action type is opt-in here.
use super::*;
use crate::{i18n::tr, text_actions_ui as ui};

#[path = "macos_text_expression.rs"]
mod expression;

pub(crate) const LIMIT: usize = 256 * 1024;
const FIELD: usize = 4096;

pub(crate) fn invalid() -> String {
    tr(
        "此文本操作不支持在 Mac 上本地运行。",
        "This text action cannot run locally on Mac.",
    )
    .into()
}

pub(crate) fn too_large() -> String {
    tr(
        "文本或操作结果超出大小限制。",
        "The input or result exceeds the size limit.",
    )
    .into()
}

fn regex_error() -> String {
    tr(
        "正则表达式不受支持，或已超出处理限额。",
        "Unsupported regular expression or processing limit exceeded.",
    )
    .into()
}

pub(crate) fn builtin(id: &str) -> Option<Value> {
    let name = id.strip_prefix("builtin:")?;
    INTERNAL_TYPES
        .iter()
        .any(|(key, _)| *key == name)
        .then(|| json!({"Type":"Internal","Data":{"ObjType":1,"Type":name}}))
}

fn label(id: &str) -> &'static str {
    match id {
        "Internal" => tr("内置操作", "Built-in action"),
        "SingleReplace" => tr("单次替换", "Replace"),
        "Pair" => tr("对符（前后缀）", "Wrap text"),
        "Send" => tr("固定文本", "Fixed text"),
        "ZExpression" => tr("本地表达式", "Local expression"),
        "RemoveEmptyLine" => tr("去除空行", "Remove empty lines"),
        "RemoveWhiteSpaceLine" => tr("去除空白行", "Remove blank lines"),
        "StandardText" => tr("规范粘贴", "Normalize text"),
        "FormatJson" => tr("格式化 JSON", "Format JSON"),
        "ZipJson" => tr("压缩 JSON", "Minify JSON"),
        "IgnoreCase" => tr("忽略大小写", "Ignore case"),
        "Multiline" => tr("多行模式", "Multiline"),
        "Singleline" => tr("单行模式", "Singleline"),
        "RightToLeft" => tr("从右向左", "Right to left"),
        "ExplicitCapture" => tr("只捕获命名组", "Capture named groups only"),
        "IgnorePatternWhitespace" => tr("忽略模式空白和注释", "Ignore pattern whitespace and comments"),
        _ => tr("不支持", "Unsupported"),
    }
}

fn dto(action: &Value, id: &str) -> Value {
    let mut dto = to_dto(action, id);
    let builtin = id.starts_with("builtin:");
    let error = Rule::parse(action).err();
    let kind = ui::action_kind(action).unwrap_or("Unknown");
    dto["type"] = json!(kind);
    dto["builtin"] = json!(builtin);
    dto["supported"] = json!(error.is_none());
    dto["unsupportedReason"] = json!(error);
    localize(&mut dto);
    if builtin {
        dto["group"] = json!(tr("内置", "Built-in"));
        dto["title"] = dto["summary"].clone();
    }
    dto
}

pub(crate) fn localize(dto: &mut Value) {
    dto["typeLabel"] = json!(label(dto["type"].as_str().unwrap_or("")));
    if dto["type"] == "Internal" {
        dto["summary"] = json!(label(dto["data"]["Type"].as_str().unwrap_or("")));
    } else if dto["type"] == "ZExpression" {
        dto["summary"] = dto["typeLabel"].clone();
        if dto["supported"] != false {
            canonicalize_expression(dto);
        }
    }
}

pub(crate) fn canonicalize_expression(action: &mut Value) {
    if ui::action_kind(action) == Some("ZExpression") {
        let key = if action.get("data").is_some() {
            "data"
        } else {
            "Data"
        };
        expression::canonicalize(&mut action[key]);
    }
}

pub(crate) fn list(actions: &[Value]) -> Value {
    let mut items: Vec<_> = actions
        .iter()
        .enumerate()
        .map(|(i, raw)| dto(raw, &i.to_string()))
        .collect();
    items.sort_by(|left, right| {
        ui::is_common(right)
            .cmp(&ui::is_common(left))
            .then_with(|| left["group"].as_str().cmp(&right["group"].as_str()))
    });
    for (name, _) in INTERNAL_TYPES {
        let id = format!("builtin:{name}");
        if let Some(raw) = builtin(&id) {
            items.push(dto(&raw, &id));
        }
    }
    let options = |items: Vec<Value>| {
        items
            .into_iter()
            .filter_map(|mut item| {
                let id = item["id"].as_str()?;
                if id == "QuickerAction" {
                    return None;
                }
                item["label"] = json!(label(id));
                Some(item)
            })
            .collect::<Vec<_>>()
    };
    json!({"actions":items, "types":options(type_options()),
        "internalTypes":options(internal_type_options()), "regexOptions":options(regex_options())})
}

fn field<'a>(data: &'a Value, key: &str) -> Result<&'a str, String> {
    let value = match data.get(key) {
        None => "",
        Some(v) => v.as_str().ok_or_else(invalid)?,
    };
    if value.contains('\0') {
        return Err(invalid());
    }
    if value.len() > FIELD {
        return Err(too_large());
    }
    Ok(value)
}

fn flag(data: &Value, key: &str, default: bool) -> Result<bool, String> {
    match data.get(key) {
        None => Ok(default),
        Some(v) => v.as_bool().ok_or_else(invalid),
    }
}

pub(crate) struct Rule<'a>(Operation<'a>);

enum Operation<'a> {
    Internal(&'a Value),
    Literal(String, String),
    Regex(Box<regex_pattern::Bounded>, String),
    Pair(&'a Value),
    Fixed(&'a str),
    Expression(expression::Expression<'a>),
}

impl<'a> Rule<'a> {
    pub(crate) fn parse(action: &'a Value) -> Result<Self, String> {
        Operation::parse(action).map(Self)
    }

    pub(crate) fn apply(&self, input: &str) -> Result<String, String> {
        self.0.apply(input)
    }

    pub(crate) fn needs_input(&self) -> bool {
        match &self.0 {
            Operation::Fixed(_) => false,
            Operation::Expression(expr) => expr.needs_input(),
            _ => true,
        }
    }
}

impl<'a> Operation<'a> {
    fn parse(action: &'a Value) -> Result<Self, String> {
        let kind = ui::action_kind(action).ok_or_else(invalid)?;
        let data = action
            .get("Data")
            .or_else(|| action.get("data"))
            .filter(|v| v.is_object())
            .ok_or_else(invalid)?;
        if flag(action, "Simulate", false)?
            || flag(action, "simulate", false)?
            || (action.get("Type").is_some() && action.get("type").is_some())
            || (action.get("Data").is_some() && action.get("data").is_some())
            || data.get("ObjType").is_some_and(|v| {
                !TYPE_CATALOG
                    .iter()
                    .any(|(name, _, code, _)| *name == kind && v.as_i64() == Some(i64::from(*code)))
            })
        {
            return Err(invalid());
        }
        for key in [
            "Title",
            "title",
            "Description",
            "description",
            "Group",
            "group",
        ] {
            if !action[key].is_null() {
                field(action, key)?;
            }
        }
        match kind {
            "Internal" => {
                let name = field(data, "Type")?;
                if !INTERNAL_TYPES.iter().any(|(key, _)| *key == name) {
                    return Err(invalid());
                }
                Ok(Self::Internal(data))
            }
            "Pair" => {
                field(data, "Prefix")?;
                field(data, "Suffix")?;
                flag(data, "MultiLines", false)?;
                flag(data, "Trim", false)?;
                Ok(Self::Pair(data))
            }
            "Send" => Ok(Self::Fixed(field(data, "Text")?)),
            "ZExpression" => expression::Expression::parse(data).map(Self::Expression),
            "SingleReplace" => {
                let pattern =
                    unescape(field(data, "Pattern")?, flag(data, "EscapePattern", false)?);
                let replacement = unescape(
                    field(data, "ReplaceMent")?,
                    flag(data, "EscapeReplaceMent", true)?,
                );
                if pattern.is_empty() {
                    return Err(tr("查找内容不能为空。", "Enter text to find.").into());
                }
                if !flag(data, "UseRegex", false)? {
                    return Ok(Self::Literal(pattern, replacement));
                }
                let options = match data.get("Options") {
                    Some(v) => v.as_i64().ok_or_else(regex_error)?,
                    None => 0,
                };
                // Preserve .NET's Compiled preference in saved rules. It has
                // no effect on the bounded engine or its resource limits.
                let options = options & !0x08;
                if options & !(1 | 2 | 4 | 16 | 32 | 0x40) != 0
                    || pattern.len() > 512
                    || replacement.matches('$').count() > 128
                {
                    return Err(regex_error());
                }
                let compiled = regex_pattern::compile_bounded(&pattern, options as i32)
                    .map_err(|_| regex_error())?;
                Ok(Self::Regex(Box::new(compiled), replacement))
            }
            _ => Err(invalid()),
        }
    }

    fn apply(&self, input: &str) -> Result<String, String> {
        if input.len() > LIMIT {
            return Err(too_large());
        }
        if input.contains('\0') {
            return Err(invalid());
        }
        let out = match self {
            Self::Internal(data) if data["Type"] == "FormatJson" || data["Type"] == "ZipJson" => {
                json_output(input, data["Type"] == "FormatJson")?
            }
            Self::Internal(data) => apply_internal(data, input).map_err(|_| invalid())?,
            Self::Fixed(text) => (*text).to_owned(),
            Self::Expression(expr) => expr.apply(input)?,
            Self::Literal(pattern, replacement) => {
                let extra = replacement.len().saturating_sub(pattern.len());
                if extra != 0
                    && input.matches(pattern.as_str()).count() > (LIMIT - input.len()) / extra
                {
                    return Err(too_large());
                }
                input.replace(pattern.as_str(), replacement)
            }
            Self::Regex(compiled, replacement) => {
                if input.len() > 32 * 1024 {
                    return Err(tr(
                        "正则替换的输入上限为 32 KiB。",
                        "Regex input is limited to 32 KiB.",
                    )
                    .into());
                }
                regex_replace::replace_bounded::<LIMIT>(compiled, input, replacement)
                    .map_err(|_| regex_error())?
            }
            Self::Pair(data) => {
                let extra = field(data, "Prefix")?.len() + field(data, "Suffix")?.len();
                let body = if data["Trim"] == true {
                    input.trim()
                } else {
                    input
                };
                let size = if data["MultiLines"] == true {
                    body.split(['\r', '\n'])
                        .filter(|line| !line.is_empty())
                        .map(|line| line.len() + extra + 2)
                        .sum::<usize>()
                        .saturating_sub(2)
                } else {
                    body.len() + extra
                };
                if size > LIMIT {
                    return Err(too_large());
                }
                apply_pair(data, input).map_err(|_| invalid())?
            }
        };
        if out.len() > LIMIT {
            return Err(too_large());
        }
        Ok(out)
    }
}

// Pretty-printing deeply nested input can produce much more than LIMIT.
fn json_output(input: &str, pretty: bool) -> Result<String, String> {
    struct Bounded(Vec<u8>);
    impl std::io::Write for Bounded {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > LIMIT - self.0.len() {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let value: Value = serde_json::from_str(input)
        .map_err(|_| tr("输入不是有效的 JSON。", "Invalid JSON input."))?;
    let mut output = Bounded(Vec::new());
    if pretty {
        serde_json::to_writer_pretty(&mut output, &value)
    } else {
        serde_json::to_writer(&mut output, &value)
    }
    .map_err(|_| too_large())?;
    String::from_utf8(output.0).map_err(|_| invalid())
}
