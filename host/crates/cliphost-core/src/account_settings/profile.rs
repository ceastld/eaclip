//! The complete wire allowlist. Never serialize a local config into a request.
use super::super::{
    normalize_hover_actions, normalize_recent_color, parse_ui_theme_api_key,
    resolve_clip_list_display_mode,
};
use crate::{
    dto::{ClipConfigDto, ClipListCustomAppearanceDto, ClipListTabMode},
    extra_settings::{sync_clip_from_global, GlobalAppConfig},
};
use serde::{Deserialize, Serialize};

pub(super) const INVALID: &str = "设置格式或版本不兼容，已保留本机配置。";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Profile {
    schema: u8,
    theme: String,
    scheme: String,
    language: String,
    background: String,
    foreground: String,
    font_size: i32,
    density: String,
    appearance: String,
    chrome: String,
    layout: String,
    show_process: bool,
    show_time: bool,
    hover_actions: Vec<String>,
    tab_mode: String,
    separate_pinned: bool,
    image_preview: bool,
    preview_height: i32,
    clear_filter: bool,
    remember_tab: bool,
    scroll_to_top: bool,
    idle_seconds: u32,
    execute_mode: i32,
    number_paste: bool,
    plain_text: bool,
    paste_with_new_line: bool,
    sort_after_paste: bool,
}

impl Profile {
    pub(super) fn read(g: &GlobalAppConfig, c: &ClipConfigDto) -> Result<Self, String> {
        let custom = c.clip_list_custom_appearance.clone().unwrap_or_default();
        let profile = Self {
            schema: 1,
            theme: parse_ui_theme_api_key(&g.ui_theme_mode),
            scheme: g.ui_color_scheme.clone(),
            language: g.ui_language.clone(),
            background: normalize_recent_color(&g.window_background_color).ok_or(INVALID)?,
            foreground: normalize_recent_color(&g.font_foreground_color).ok_or(INVALID)?,
            font_size: c.clip_list_font_size_px,
            density: c.clip_list_layout_density.clone(),
            appearance: c
                .clip_list_appearance_slot
                .clone()
                .unwrap_or_else(|| "standard".into()),
            chrome: custom.chrome,
            layout: custom.layout,
            show_process: custom.show_process,
            show_time: custom.show_time,
            hover_actions: custom.hover_actions,
            tab_mode: c.clip_list_tab_mode.as_str().into(),
            separate_pinned: c.clip_list_separate_pinned_ui,
            image_preview: c.clip_list_image_hover_preview_enabled,
            preview_height: c.clip_list_image_preview_max_height_px,
            clear_filter: c.clear_filter_while_hide,
            remember_tab: c.remember_clipboard_tab,
            scroll_to_top: c.auto_scroll_to_top,
            idle_seconds: c.auto_scroll_to_top_idle_seconds,
            execute_mode: c.clip_list_execute_mode,
            number_paste: c.using_number_key_to_paste,
            plain_text: c.plain_text_paste_by_default,
            paste_with_new_line: c.paste_with_new_line,
            sort_after_paste: c.auto_sort_after_paste.unwrap_or(false),
        };
        profile.validate()?;
        Ok(profile)
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        if self.schema != 1
            || self.theme != parse_ui_theme_api_key(&self.theme)
            || !matches!(
                self.scheme.as_str(),
                "neutral" | "slate" | "jade" | "violet"
            )
            || !matches!(self.language.as_str(), "system" | "zh-CN" | "en")
            || normalize_recent_color(&self.background).as_ref() != Some(&self.background)
            || normalize_recent_color(&self.foreground).as_ref() != Some(&self.foreground)
            || self.font_size != ClipConfigDto::clamp_list_font_size_px(self.font_size.into())
            || !matches!(self.density.as_str(), "compact" | "relaxed")
            || !matches!(self.appearance.as_str(), "simple" | "standard" | "custom")
            || !matches!(self.chrome.as_str(), "rounded" | "hairline" | "flush")
            || !matches!(self.layout.as_str(), "minimal" | "standard")
            || normalize_hover_actions(&self.hover_actions) != self.hover_actions
            || self.tab_mode != ClipListTabMode::parse(&self.tab_mode).as_str()
            || !(40..=640).contains(&self.preview_height)
            || !(1..=86400).contains(&self.idle_seconds)
            || !(1..=3).contains(&self.execute_mode)
        {
            return Err(INVALID.into());
        }
        Ok(())
    }

    // Use the cloud on first join and for simultaneous edits of the same field.
    // When saving a completed request, preserve edits made during the round trip.
    pub(super) fn merge(
        &self,
        base: Option<&Self>,
        local: &Self,
        prefer_local: bool,
    ) -> Result<Self, String> {
        let Some(base) = base else {
            return Ok(self.clone());
        };
        let encode = |p: &Self| serde_json::to_value(p).map_err(|_| INVALID);
        let (mut result, base, local) = (encode(self)?, encode(base)?, encode(local)?);
        for (key, value) in result.as_object_mut().ok_or(INVALID)? {
            if local[key] != base[key] && (prefer_local || *value == base[key]) {
                *value = local[key].clone();
            }
        }
        serde_json::from_value(result).map_err(|_| INVALID.into())
    }

    pub(super) fn apply(
        &self,
        g: &mut GlobalAppConfig,
        c: &mut ClipConfigDto,
    ) -> Result<(), String> {
        self.validate()?;
        g.ui_theme_mode = self.theme.clone();
        g.ui_color_scheme = self.scheme.clone();
        g.ui_language = self.language.clone();
        g.window_background_color = self.background.clone();
        g.font_foreground_color = self.foreground.clone();
        sync_clip_from_global(c, g);
        c.clip_list_font_size_px = self.font_size;
        c.clip_list_layout_density = self.density.clone();
        c.clip_list_appearance_slot = Some(self.appearance.clone());
        c.clip_list_appearance_migrated = true;
        c.clip_list_custom_appearance = Some(ClipListCustomAppearanceDto {
            chrome: self.chrome.clone(),
            layout: self.layout.clone(),
            show_process: self.show_process,
            show_time: self.show_time,
            hover_actions: self.hover_actions.clone(),
        });
        c.clip_list_display_mode = resolve_clip_list_display_mode(c);
        c.clip_list_tab_mode = ClipListTabMode::parse(&self.tab_mode);
        c.clip_list_separate_pinned_ui = self.separate_pinned;
        c.clip_list_image_hover_preview_enabled = self.image_preview;
        c.clip_list_image_preview_max_height_px = self.preview_height;
        c.clear_filter_while_hide = self.clear_filter;
        c.remember_clipboard_tab = self.remember_tab;
        c.auto_scroll_to_top = self.scroll_to_top;
        c.auto_scroll_to_top_default_applied = true;
        c.auto_scroll_to_top_idle_seconds = self.idle_seconds;
        c.clip_list_execute_mode = self.execute_mode;
        c.using_number_key_to_paste = self.number_paste;
        c.plain_text_paste_by_default = self.plain_text;
        c.paste_with_new_line = self.paste_with_new_line;
        c.auto_sort_after_paste = Some(self.sort_after_paste);
        Ok(())
    }
}
