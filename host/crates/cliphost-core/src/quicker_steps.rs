//! Offline Quicker step clipboard presentation, aligned with C# `StepClipboardPresentation`.

use serde_json::{json, Map, Value};

const PREVIEW_LINE_LIMIT: usize = 4;
const DEFAULT_STEP_ICON: &str = "fa:Light_ListOl";
const STEP_LABEL: &str = "Quicker 步骤";

fn offline_runner(key: &str) -> Option<(&'static str, &'static str)> {
    match key.to_ascii_lowercase().as_str() {
        "sys:runscript" => Some(("运行脚本", "fa:Light_Scroll:#6aaded")),
        "sys:csscript" => Some(("运行C#代码", "fa:Light_Scroll:#6aaded")),
        "sys:subprogram" => Some(("运行子程序", "fa:Solid_Cubes:#3196F4")),
        "sys:assign" => Some(("赋值", "fa:Light_Edit:#6aaded")),
        "sys:evalexpression" => Some(("执行表达式", "fa:Light_Code")),
        "sys:notify" => Some(("提示消息", "fa:Light_Bullhorn:#6aaded")),
        "sys:msgbox" => Some(("弹窗提示或确认", DEFAULT_STEP_ICON)),
        "sys:getsysinfo" => Some(("获取系统或动作信息", "fa:Light_Cog:#6aaded")),
        "sys:keyoperation" => Some(("按键操作", "fa:Light_Keyboard:#6aaded")),
        "sys:numcompare" => Some(("比较数字", "fa:Light_Calculator:#6aaded")),
        "sys:keyinput" => Some(("模拟按键A（录入）", "fa:Light_Keyboard:#6aaded")),
        "sys:sendkeys" => Some(("模拟按键B（参数）", "fa:Light_Keyboard:#6aaded")),
        "sys:waitkeyboard" => Some(("等待按键", "fa:Light_Keyboard:#6aaded")),
        _ => None,
    }
}

pub fn analyze(steps_data: &str) -> Value {
    if steps_data.trim().is_empty() {
        return empty_analysis();
    }
    let Ok(root) = serde_json::from_str::<Value>(steps_data) else {
        // 损坏的片段可能包含表达式、令牌或其他参数，不能将原文当作摘要。
        let mut body = empty_analysis();
        body["previewText"] = json!(STEP_LABEL);
        return body;
    };
    let steps = root
        .get("Steps")
        .or_else(|| root.get("steps"))
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or_default();
    let variables = root
        .get("Variables")
        .or_else(|| root.get("variables"))
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or_default();
    let step_count = count_steps(steps);
    let preview_lines: Vec<Value> = steps
        .iter()
        .filter_map(|v| v.as_object())
        .take(PREVIEW_LINE_LIMIT)
        .map(present_step)
        .collect();
    let preview_text = build_preview_text(&preview_lines, step_count, variables);
    let primary_icon = preview_lines
        .first()
        .and_then(|v| v.get("icon").and_then(|i| i.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            if step_count > 0 {
                DEFAULT_STEP_ICON.to_string()
            } else {
                String::new()
            }
        });
    json!({
        "stepCount": step_count,
        "variableCount": variables.len(),
        "previewLines": preview_lines,
        "previewText": preview_text,
        "primaryIcon": primary_icon,
        "stats": { "count": step_count, "variableCount": variables.len() },
        "statsLabel": format!("{step_count} 步 · {} 变量", variables.len()),
    })
}

/// C# `QuickerActionStepsSummaryDto` (offline `ClipHostStepPresentationLocal.ToSummaryDto`).
pub fn summary_dto(steps_data: &str) -> Value {
    let analysis = analyze(steps_data);
    json!({
        "stepCount": analysis["stepCount"],
        "variableCount": analysis["variableCount"],
        "statsLabel": analysis["statsLabel"],
        "previewText": analysis["previewText"],
        "primaryIcon": analysis["primaryIcon"],
    })
}

/// C# `QuickerActionStepsPresentationDto` (offline `ToPresentationDto`).
pub fn presentation_dto(steps_data: &str) -> Value {
    let analysis = analyze(steps_data);
    json!({
        "stepCount": analysis["stepCount"],
        "variableCount": analysis["variableCount"],
        "statsLabel": analysis["statsLabel"],
        "previewText": analysis["previewText"],
        "primaryIcon": analysis["primaryIcon"],
        "previewLines": analysis["previewLines"],
    })
}

pub fn build_summary(steps_data: &str) -> String {
    if steps_data.trim().is_empty() {
        return String::new();
    }
    analyze(steps_data)["previewText"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(STEP_LABEL)
        .to_owned()
}

fn empty_analysis() -> Value {
    json!({
        "stepCount": 0,
        "variableCount": 0,
        "previewLines": [],
        "previewText": "",
        "primaryIcon": "",
        "stats": { "count": 0, "variableCount": 0 },
        "statsLabel": "0 步 · 0 变量",
    })
}

fn is_disabled(step: &Map<String, Value>) -> bool {
    ["Disabled", "disabled"]
        .into_iter()
        .any(|key| step.get(key).and_then(Value::as_bool) == Some(true))
        || ["Enabled", "enabled"]
            .into_iter()
            .any(|key| step.get(key).and_then(Value::as_bool) == Some(false))
}

fn count_steps(steps: &[Value]) -> i32 {
    let mut count = 0;
    for step in steps.iter().filter_map(|v| v.as_object()) {
        if is_disabled(step) {
            continue;
        }
        count += 1;
        for (upper, lower) in [("IfSteps", "ifSteps"), ("ElseSteps", "elseSteps")] {
            if let Some(inner) = step
                .get(upper)
                .or_else(|| step.get(lower))
                .and_then(Value::as_array)
            {
                count += count_steps(inner);
            }
        }
    }
    count
}

// 只显示字面量摘要，跳过变量、表达式和不明确的绑定。
fn literal_summary(step: &Map<String, Value>) -> Option<&str> {
    let params = step
        .get("inputParams")
        .or_else(|| step.get("InputParams"))?
        .as_object()?;
    if params
        .keys()
        .any(|key| key.eq_ignore_ascii_case("summary.var"))
    {
        return None;
    }
    let value = match (params.get("summary"), params.get("Summary")) {
        (Some(value), None) | (None, Some(value)) => value,
        _ => return None,
    };
    let text = match value {
        Value::String(text) => text.as_str(),
        Value::Object(binding) if binding.len() == 1 => binding
            .get("value")
            .or_else(|| binding.get("Value"))?
            .as_str()?,
        _ => return None,
    }
    .trim();
    (!text.is_empty() && !text.starts_with("$=") && !text.starts_with("$$")).then_some(text)
}

fn present_step(step: &Map<String, Value>) -> Value {
    let key = step
        .get("StepRunnerKey")
        .or_else(|| step.get("stepRunnerKey"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let offline = offline_runner(&key);
    let title = offline
        .map(|(title, _)| title.to_string())
        .unwrap_or_else(|| {
            if key.is_empty() {
                "步骤".into()
            } else {
                key.clone()
            }
        });
    let summary = literal_summary(step).unwrap_or(&title);
    let disabled = is_disabled(step);
    let display = if summary == title {
        title.clone()
    } else {
        format!("{title}: {summary}")
    };
    let icon = step
        .get("Icon")
        .or_else(|| step.get("icon"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| offline.map(|(_, icon)| icon.to_string()))
        .unwrap_or_else(|| DEFAULT_STEP_ICON.to_string());
    json!({
        "icon": icon,
        "title": title,
        "summary": summary,
        "displayText": display,
        "summarySuffix": if summary == title { String::new() } else { format!(": {summary}") },
        "disabled": disabled,
    })
}

fn build_preview_text(lines: &[Value], step_count: i32, variables: &[Value]) -> String {
    if lines.is_empty() && step_count == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut visible_enabled = 0;
    for line in lines {
        if !out.is_empty() {
            out.push('\n');
        }
        if line["disabled"] == true {
            out.push_str("[已禁用] ");
        } else {
            visible_enabled += 1;
        }
        if let Some(text) = line.get("displayText").and_then(|v| v.as_str()) {
            out.push_str(text);
        }
    }
    if step_count > visible_enabled {
        out.push_str(&format!("\n… 共 {step_count} 步"));
    }
    let keys: Vec<&str> = variables
        .iter()
        .filter_map(|v| {
            v.get("Key")
                .or_else(|| v.get("key"))
                .and_then(|k| k.as_str())
        })
        .filter(|k| !k.is_empty())
        .take(12)
        .collect();
    if !keys.is_empty() {
        out.push_str("\n变量: ");
        out.push_str(&keys.join("  "));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_offline_runner_and_variables() {
        let raw = r#"{
            "Steps": [
                { "StepRunnerKey": "sys:assign", "inputParams": { "summary": "x=1" } },
                { "StepRunnerKey": "sys:notify", "Disabled": true }
            ],
            "Variables": [{ "Key": "x" }]
        }"#;
        let analysis = analyze(raw);
        assert_eq!(analysis["stepCount"], 1);
        assert_eq!(analysis["variableCount"], 1);
        assert!(analysis["previewText"]
            .as_str()
            .unwrap()
            .contains("赋值: x=1"));
        assert!(analysis["previewText"]
            .as_str()
            .unwrap()
            .contains("变量: x"));
        assert_eq!(analysis["primaryIcon"], "fa:Light_Edit:#6aaded");
        let summary = summary_dto(raw);
        assert!(summary.get("previewLines").is_none());
        assert_eq!(summary["stepCount"], 1);
        assert_eq!(summary["primaryIcon"], analysis["primaryIcon"]);
        assert_eq!(build_summary("not-json"), STEP_LABEL);
        assert_eq!(build_summary("{"), "Quicker 步骤");
        assert_eq!(summary_dto("")["primaryIcon"], "");
    }

    #[test]
    fn disabled_parents_remain_visible_but_skip_both_branches() {
        for (key, value) in [
            ("Enabled", false),
            ("enabled", false),
            ("Disabled", true),
            ("disabled", true),
        ] {
            let raw = json!({"steps": [
                {"stepRunnerKey": "sys:notify", (key):value,
                 "ifSteps":[{"StepRunnerKey":"sys:assign"}], "ElseSteps":[{}]},
                {"StepRunnerKey":"sys:assign", "Enabled":true, "disabled":false,
                 "IfSteps":[{"enabled":false,"ifSteps":[{}]}, {"Disabled":false}],
                 "elseSteps":[{"Enabled":"false", "disabled":1}]}
            ]})
            .to_string();
            let dto = presentation_dto(&raw);
            assert_eq!(dto["stepCount"], 3);
            assert_eq!(dto["previewLines"][0]["disabled"], true);
            assert_eq!(dto["previewLines"][1]["disabled"], false);
            assert_eq!(dto["previewText"], "[已禁用] 提示消息\n赋值\n… 共 3 步");
            assert_eq!(summary_dto(&raw)["statsLabel"], "3 步 · 0 变量");
        }
        let all_off = analyze(r#"{"Steps":[{"Enabled":false},{"Disabled":true}]}"#);
        assert_eq!(all_off["stepCount"], 0);
        assert_eq!(all_off["previewLines"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn previews_flat_and_wrapped_literal_summaries_without_unrelated_parameters() {
        let raw = r#"{
            "Steps":[
                {"StepRunnerKey":"sys:assign","InputParams":{"Summary":{"Value":"  数量  "},"token":"private"}},
                {"stepRunnerKey":"sys:notify","inputParams":{"summary":{"value":"已完成"}}},
                {"InputParams":{"summary":"扁平"}},
                {"inputParams":{"Summary":{"Value":"$5"}}},
                {"inputParams":{"summary":{"value":"private fifth line"}}}
            ],
            "Variables":[{"Key":"x","DefaultValue":"private"}]
        }"#;
        let dto = presentation_dto(raw);
        let lines = dto["previewLines"].as_array().unwrap();
        assert_eq!(lines.len(), PREVIEW_LINE_LIMIT);
        assert_eq!(lines[0]["displayText"], "赋值: 数量");
        assert_eq!(lines[1]["summarySuffix"], ": 已完成");
        assert_eq!(lines[2]["summary"], "扁平");
        assert_eq!(lines[3]["summary"], "$5");
        assert_eq!(dto["stepCount"], 5);
        assert!(!dto.to_string().contains("private"));
        assert_eq!(build_summary(raw), dto["previewText"]);
    }

    #[test]
    fn refuses_variable_expression_and_ambiguous_summaries() {
        for params in [
            json!({"summary":{"varKey":"private"}}),
            json!({"summary":{"varKey":"x","value":"private"}}),
            json!({"Summary":{"VarKey":"x","Value":"private"}}),
            json!({"summary.var":"x","summary":"private"}),
            json!({"Summary":{"Value":"private","value":"other"}}),
            json!({"summary":"private","Summary":"other"}),
            json!({"summary":{"value":"  $=private"}}),
            json!({"Summary":{"Value":"$$private"}}),
            json!({"summary":"$=private"}),
            json!({"summary":"  $$private"}),
            json!({"summary":{"value":{"token":"private"}}}),
            json!({"summary":{"value":false}}),
        ] {
            let raw =
                json!({"steps":[{"stepRunnerKey":"sys:notify","inputParams":params}]}).to_string();
            let dto = analyze(&raw);
            assert_eq!(dto["previewText"], "提示消息");
            assert_eq!(dto["previewLines"][0]["summarySuffix"], "");
            assert!(!dto.to_string().contains("private"));
        }
    }

    #[test]
    fn unrecognized_data_never_echoes_input_or_unwraps_an_action() {
        for raw in [
            "private",
            r#""private""#,
            r#"{"Steps":"private""#,
            r#"[{"inputParams":{"summary":"private"}}]"#,
            r#"{"operationPayload":{"steps":[{"inputParams":{"summary":"private"}}]}}"#,
        ] {
            assert_eq!(build_summary(raw), STEP_LABEL);
            assert_eq!(summary_dto(raw)["stepCount"], 0);
            assert!(!analyze(raw).to_string().contains("private"));
        }
        assert_eq!(build_summary("   "), "");
    }
}
