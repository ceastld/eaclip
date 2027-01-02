//! 将截图工作区嵌入已有 GPUI 窗口。宿主持有 Workspace，负责导航和顶层窗口生命周期。
//! 这里不创建 Application、顶层窗口、托盘或全局热键监听器。

use crate::settings_view::{main_page::MainPage, SettingsTab, SettingsView};
use gpui::{prelude::*, AnyElement, App, Entity, Window};
use std::{rc::Rc, time::SystemTime};

pub use crate::toolbar_icons::IconAssets;

pub(crate) type Navigate = Rc<dyn Fn(&'static str)>;

/// 流程行保留截图工作区的录入与编辑事件，交给宿主和普通动作一起排版。
pub struct ActionList {
    pub flows: Vec<(String, AnyElement)>,
    pub flows_only: bool,
    pub width: f32,
}

impl ActionList {
    /// Search results and clipboard-only mode can render these controls before
    /// a Workspace exists. They must not inherit the worker's OS defaults.
    pub fn prepare_controls<T>(tokens: &T, dark: bool, english: bool, cx: &mut App)
    where
        T: serde::Serialize + Clone + PartialEq + 'static,
    {
        crate::theme::update_host_theme(tokens, cx);
        crate::theme::apply_embedded(dark, english, cx);
    }
}

pub(crate) struct ActionListHost {
    owner: gpui::EntityId,
    pub render: Box<dyn Fn(ActionList, &mut Window, &mut App) -> AnyElement>,
}

/// All editors share the inner width and scroll viewport supplied by the host.
pub struct SettingsContent {
    pub sections: Vec<(&'static str, AnyElement)>,
    pub width: f32,
    pub inset: f32,
    pub toolbar_grouped: bool,
}

pub(crate) struct SettingsFlow {
    pub tabs: Vec<(&'static str, SettingsTab)>,
    pub render: Box<dyn Fn(SettingsContent, &mut App) -> AnyElement>,
}

#[derive(Default)]
pub(crate) struct Panel {
    pub(crate) route: &'static str,
    pub(crate) active: bool,
    pub(crate) width: f32,
    pub(crate) navigate: Option<Navigate>,
}

#[derive(Clone, Copy)]
pub(crate) struct Route {
    pub(crate) key: &'static str,
    pub(crate) page: MainPage,
    pub(crate) tab: Option<SettingsTab>,
}

impl Route {
    const fn content(key: &'static str, page: MainPage) -> Self {
        Self {
            key,
            page,
            tab: None,
        }
    }

    const fn settings(key: &'static str, tab: SettingsTab) -> Self {
        Self {
            key,
            page: MainPage::Settings,
            tab: Some(tab),
        }
    }
}

const ROUTES: &[Route] = &[
    Route::content("gallery", MainPage::History),
    Route::content("pins", MainPage::Pins),
    Route::content("tools", MainPage::History),
    Route::content("help", MainPage::Help),
    // 旧入口只管理截图历史，随开关定位到截图开头。
    Route::settings("general", SettingsTab::Capture),
    Route::settings("capture", SettingsTab::Capture),
    Route::settings("pin", SettingsTab::Pin),
    Route::settings("ocr", SettingsTab::Ocr),
    Route::settings("translation", SettingsTab::Translation),
    Route::settings("hotkeys", SettingsTab::Hotkeys),
    Route::settings("action-keys", SettingsTab::Hotkeys),
    Route::settings("quick-actions", SettingsTab::Hotkeys),
    Route::settings("save", SettingsTab::Save),
    Route::settings("toolbar", SettingsTab::Toolbar),
];

/// The host decorates the painted card. Commands still belong to the gallery.
pub type GalleryHover = Rc<dyn Fn(AnyElement, &str, usize, GalleryPreview) -> AnyElement>;

pub enum GalleryPreview {
    Text(String),
    Video(std::path::PathBuf),
    Image {
        path: std::path::PathBuf,
        can_pin: bool,
        invoke: Rc<dyn Fn(&str, &mut App)>,
    },
}

pub struct Workspace {
    view: Entity<SettingsView>,
    navigate: Option<Navigate>,
}

impl Workspace {
    pub fn accepts(page: &str) -> bool {
        ROUTES.iter().any(|route| route.key == page)
    }

    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            view: cx.new(|cx| SettingsView::new_panel(window, cx)),
            navigate: None,
        }
    }

    /// Configure the clipboard's independent gallery before its first scan.
    /// The workbench retains its own category, search, selection and tools.
    pub fn set_clipboard_gallery_range(
        &self,
        range: (Option<SystemTime>, Option<SystemTime>),
        cx: &mut App,
    ) {
        self.view
            .update(cx, |view, cx| view.configure_clipboard_gallery(range, cx));
    }

    pub fn set_gallery_hover(&self, hover: GalleryHover, cx: &mut App) {
        self.view.update(cx, |view, _| view.set_gallery_hover(hover));
    }

    pub fn gallery_search(&self, cx: &mut App) -> AnyElement {
        self.view
            .update(cx, |view, cx| view.clipboard_gallery_search(cx))
    }

    pub fn focus_gallery_search(&self, window: &mut Window, cx: &mut App) {
        self.view
            .update(cx, |view, cx| view.focus_gallery_search(window, cx));
    }

    pub fn focus_gallery(&self, window: &mut Window, cx: &App) {
        window.focus(&self.view.read(cx).history_focus_handle());
    }

    #[cfg(debug_assertions)]
    pub fn gallery_diagnostics(&self, cx: &App) -> (usize, bool, usize) {
        self.view.read(cx).gallery_diagnostics(cx)
    }

    /// 同一工作区内的跳转同步到宿主的导航。回调应通过事件派发，避免重借当前实体。
    pub fn on_navigate(&mut self, handler: impl Fn(&'static str) + 'static) {
        self.navigate = Some(Rc::new(handler));
    }

    /// Install once when attaching to the host. Each section keeps the same
    /// SettingsView, so scrolling never transfers or discards an editor draft.
    pub fn set_settings_flow(
        &self,
        sections: impl IntoIterator<Item = (&'static str, &'static str)>,
        render: impl Fn(SettingsContent, &mut App) -> AnyElement + 'static,
        cx: &mut App,
    ) {
        let tabs = sections
            .into_iter()
            .map(|(id, key)| {
                let tab = ROUTES
                    .iter()
                    .find(|route| route.key == key)
                    .and_then(|route| route.tab)
                    .expect("capture settings section");
                (id, tab)
            })
            .collect();
        self.view.update(cx, |view, _| {
            view.settings_flow = Some(SettingsFlow {
                tabs,
                render: Box::new(render),
            });
        });
    }

    pub fn settings_composing(&self, cx: &App) -> bool {
        self.view.read(cx).settings_composing(cx)
    }

    /// 兼容只在流程列表上方提供一块独立视图的宿主。
    pub fn set_action_header(&self, header: Option<gpui::AnyView>, cx: &mut App) {
        let rows = &self.view.read(cx).quick_actions.rows;
        if rows.host.is_none()
            && rows.header.as_ref().map(|v| v.entity_id()) == header.as_ref().map(|v| v.entity_id())
        {
            return;
        }
        self.view.update(cx, |view, cx| {
            view.quick_actions.rows.host = None;
            view.quick_actions.rows.header = header;
            cx.notify();
        });
    }

    /// 宿主负责分组，工作区统一滚动并在编辑流程时隐藏列表。
    pub fn set_action_list<T: 'static>(
        &self,
        owner: Entity<T>,
        render: fn(&mut T, ActionList, &mut Window, &mut gpui::Context<T>) -> AnyElement,
        cx: &mut App,
    ) {
        let previous = self.view.read(cx).quick_actions.rows.host.as_ref();
        if previous.is_some_and(|host| host.owner == owner.entity_id()) {
            return;
        }
        self.view.update(cx, |view, cx| {
            view.quick_actions.rows.header = None;
            view.quick_actions.rows.host = Some(ActionListHost {
                owner: owner.entity_id(),
                render: Box::new(move |list, window, cx| {
                    owner.update(cx, |form, cx| render(form, list, window, cx))
                }),
            });
            cx.notify();
        });
    }

    /// 旧动作页、搜索命中流程时调用一次。切换筛选不会改变已保存的动作。
    pub fn show_action_flows(&self, cx: &mut App) {
        self.view
            .update(cx, |view, cx| view.filter_action_rows(true, cx));
    }

    pub fn show_all_actions(&self, cx: &mut App) {
        self.view
            .update(cx, |view, cx| view.filter_action_rows(false, cx));
    }

    /// 宿主从指定动作跳转时，在挂载 hotkeys 面板后调用一次。
    pub fn select_extra_action(&self, action: &str, cx: &mut App) {
        let Some(target) = crate::settings_hotkey::extra_target(action) else {
            return;
        };
        self.view.update(cx, |view, cx| {
            if view.panel_route("hotkeys") && !view.recording_hotkey {
                view.quick_actions.extra_target = Some(target);
                cx.notify();
            }
        });
    }

    /// 在 panel 之前传入宿主当前 ThemeTokens（含自定义颜色）。
    /// 工作进程从宿主发布的同一组配色中选择对应的明暗版本。
    pub fn set_theme<T>(&self, tokens: &T, cx: &mut App)
    where
        T: serde::Serialize + Clone + PartialEq + 'static,
    {
        if crate::theme::update_host_theme(tokens, cx) {
            self.view.update(cx, |_, cx| cx.notify());
        }
    }

    /// 嵌入窗口右侧的内容区，宿主只分配宽高，不额外包裹滚动区。
    pub fn panel(
        &self,
        page: &str,
        dark: bool,
        english: bool,
        width: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Some(route) = ROUTES.iter().find(|route| route.key == page).copied() else {
            return gpui::div()
                .child(tr!("未知截图页面", "Unknown capture page"))
                .into_any_element();
        };
        let appearance = crate::theme::apply_embedded(dark, english, cx);
        let width = width.max(1.);
        let placement = self
            .view
            .read(cx)
            .embedded
            .as_ref()
            .expect("embedded workspace");
        let entering = !placement.active || placement.route != route.key;
        let changed = entering || (placement.width - width).abs() > 0.5 || appearance;
        if changed {
            self.view.update(cx, |view, cx| {
                view.show_panel(route, width, self.navigate.clone(), entering, window, cx);
            });
        }
        self.view.clone().into_any_element()
    }

    /// 在隐藏、导航离开与关闭前使用。未保存的草稿和活动工具由原页面自行确认。
    pub fn can_leave(&self, cx: &App) -> bool {
        self.view.read(cx).panel_can_leave(cx)
    }

    pub fn is_editing_input(&self, cx: &App) -> bool {
        self.view.read(cx).panel_editing(cx)
    }

    pub fn is_overlay_open(&self, cx: &App) -> bool {
        self.view.read(cx).panel_overlay()
    }

    /// 释放后台播放与原生录入，保留已有的选择、搜索、工具草稿和用户未提交的输入。
    pub fn suspend(&self, window: &mut Window, cx: &mut App) {
        self.view
            .update(cx, |view, cx| view.suspend_panel(window, cx));
    }
}

/// 仅供独立的调试预览进程在初始化工作区前调用，要求专用空目录。
/// 历史页仍按正式流程扫描、索引、解码，预览不依赖任何日常数据。
#[cfg(debug_assertions)]
pub fn seed_preview(paths: &[std::path::PathBuf]) -> crate::Result<()> {
    use std::{fs, path::PathBuf};
    let root = std::env::var_os("RUSTSHOT_DATA_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or("截图预览要求将 RUSTSHOT_DATA_DIR 设为全新的绝对路径")?;
    fs::create_dir_all(&root)?;
    if fs::read_dir(&root)?.next().is_some() {
        return Err("截图预览不能使用已有数据的目录".into());
    }
    let mut preferences = crate::preferences::Preferences::default();
    preferences.history = true;
    preferences.save()?;
    let limits = crate::image_tools::ToolLimits::default();
    for path in paths {
        crate::image_collection::ensure_local_file(path)?;
        let decoded = crate::image_decode::decode_path_with_budget(
            path,
            limits.max_input_pixels.saturating_mul(4),
        )?;
        crate::history::record_required(&decoded.image)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_routes_cover_every_settings_page_and_content_area() {
        for (index, route) in ROUTES.iter().enumerate() {
            assert!(Workspace::accepts(route.key));
            assert!(ROUTES[..index].iter().all(|other| other.key != route.key));
            assert_eq!(route.page == MainPage::Settings, route.tab.is_some());
        }
        for tab in [
            SettingsTab::Capture,
            SettingsTab::Pin,
            SettingsTab::Ocr,
            SettingsTab::Translation,
            SettingsTab::Hotkeys,
            SettingsTab::Save,
            SettingsTab::Toolbar,
        ] {
            assert!(ROUTES.iter().any(|route| route.tab == Some(tab)));
        }
        for route in ["quick-actions", "action-keys", "hotkeys"] {
            assert!(Workspace::accepts(route));
        }
        assert!(!Workspace::accepts("unknown"));
    }

    #[test]
    fn capture_controls_resolve_to_their_embedded_tabs() {
        assert_eq!(SettingsTab::default(), SettingsTab::Capture);
        for (route, control) in [
            ("general", "settings-history"),
            ("capture", "settings-history"),
            ("save", "settings-save-directory"),
            ("ocr", "settings-text-copy-only"),
            ("ocr", "settings-ocr-profile-tiny"),
            ("ocr", "settings-ocr-warmup-standby"),
            ("pin", "settings-pin-auto-ocr"),
            ("capture", "settings-remote-display-auto"),
        ] {
            let tab = ROUTES.iter().find(|r| r.key == route).unwrap().tab.unwrap();
            assert_eq!(SettingsTab::for_control(control), Some(tab), "{control}");
        }
    }
}
