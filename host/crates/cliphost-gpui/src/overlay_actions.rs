//! JSON view adapter for the core's pure native overlay action model.
pub use cliphost_core::overlay_row_actions::*;

use serde_json::Value;

pub fn row_item(item: &Value) -> RowItem {
    RowItem {
        kind: item["kind"].as_str().unwrap_or("").to_string(),
        display_text: item["displayText"].as_str().unwrap_or("").to_string(),
        summary: item["summary"].as_str().unwrap_or("").to_string(),
        title: item["title"].as_str().unwrap_or("").to_string(),
        file_paths: item["filePaths"]
            .as_array()
            .map(|paths| {
                paths
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        file_count: item["fileCount"].as_u64().unwrap_or(0) as usize,
    }
}

pub fn external_provider(state: &Value) -> Option<&'static str> {
    external_pin_provider(
        state["snipasteAvailable"] == true,
        state["pixPinAvailable"] == true,
    )
}

pub fn pin_label(provider: &str) -> &'static str {
    use cliphost_core::i18n::tr;
    if provider == FUSION_PIN {
        tr("贴到屏幕", "Pin to screen")
    } else {
        tr("贴图", "Pin image")
    }
}

pub fn available_actions(item: &Value, state: &Value, capture_enabled: bool) -> Vec<RowAction> {
    row_actions_with_capture(
        &row_item(item),
        [
            state["shortcut1Action"].as_str().unwrap_or("auto"),
            state["shortcut2Action"].as_str().unwrap_or("auto"),
        ],
        external_provider(state),
        capture_enabled,
    )
}
