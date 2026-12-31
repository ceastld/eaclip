//! The global page keeps the approved managed path only in its save draft.
//! No editable path, clipboard contents or automatic file discovery.
use super::*;
use std::path::PathBuf;

pub(super) const KEY: &str = "WindowBackgroundImagePath";

pub(super) fn label(path: &str) -> &'static str {
    if path.is_empty() {
        tr("未选择图片", "No image selected")
    } else if path.ends_with(".gif") {
        tr("已选择 GIF", "GIF selected")
    } else {
        tr("已选择图片", "Image selected")
    }
}

fn selection(paths: Option<Vec<PathBuf>>) -> Result<Option<PathBuf>, String> {
    let Some(mut paths) = paths else {
        return Ok(None);
    };
    if paths.len() != 1 {
        return Err(tr("请选择一张本机图片。", "Select one local image.").into());
    }
    Ok(paths.pop())
}

#[cfg(target_os = "macos")]
impl SettingsForm {
    pub(super) fn pick_macos_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.config_id != "global"
            || !self.field_visible(KEY)
            || !self
                .field(KEY)
                .is_some_and(|field| kind(field) == Kind::ImageFile)
            || !self.folder_pickers.browse_enabled(KEY, self.leave_locked)
            || !window.is_window_active()
            || cfg!(test)
            || cliphost_core::NATIVE_ACCEPTANCE_BUILD
            || cliphost_core::is_headless()
            || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
        {
            return;
        }
        if !self.host.native_path_dialogs_enabled() {
            self.message = Some(FormMessage::Raw(
                true,
                tr(
                    "当前数据环境不允许选择本机图片。请检查数据目录设置。",
                    "Local images are unavailable in this session. Check the data folder settings.",
                ).into(),
            ));
            cx.notify();
            return;
        }
        let Some(input) = self.inputs.get(KEY) else {
            return;
        };
        let input_id = input.entity_id();
        let previous = input.read(cx).text().to_owned();
        let generation = self.generation;
        let leave = self.leave_epoch;
        let owner = window.window_handle().window_id().as_u64() as isize;
        let Ok(ticket) = self.host.capture_native_picker_window(owner) else {
            self.message = Some(FormMessage::Raw(
                true,
                tr(
                    "请重新打开工作台后选择图片。",
                    "Reopen Workspace and choose the image again.",
                )
                .into(),
            ));
            cx.notify();
            return;
        };
        let Some(lease) = self
            .folder_pickers
            .accept(KEY, input.read(cx).is_composing())
        else {
            return;
        };
        self.pending_pickers += 1;
        self.message = None;
        cx.notify();

        // GPUI uses an asynchronous NSOpenPanel with alias resolution disabled.
        let panel = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr("选择背景图", "Choose Background").into()),
        });
        let host = self.host.clone();
        cx.spawn_in(window, async move |this, cx| {
            let unavailable = || {
                tr(
                    "无法选择背景图，请重试。",
                    "Could not choose a background image. Try again.",
                )
                .to_string()
            };
            let picked = panel
                .await
                .map_err(|_| unavailable())
                .and_then(|reply| reply.map_err(|_| unavailable()))
                .and_then(selection);
            let result = match picked {
                Ok(Some(path))
                    if lease.current() && host.native_picker_window_is_current(&ticket) =>
                {
                    let request = ticket.clone();
                    let current = lease.clone();
                    cx.background_executor()
                        .spawn(async move {
                            host.macos_import_background(&path, &request, || current.current())
                        })
                        .await
                        .map(Some)
                }
                Ok(_) => Ok(None),
                Err(error) => Err(error),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(active) = this.folder_pickers.finish(KEY, &lease) else {
                    return;
                };
                this.pending_pickers = this.pending_pickers.saturating_sub(1);
                cx.notify();
                if !active
                    || this.leave_locked
                    || this.leave_epoch != leave
                    || this.generation != generation
                    || this.config_id != "global"
                    || !this.field_visible(KEY)
                    || !this.host.native_picker_window_is_current(&ticket)
                {
                    return;
                }
                let Some(input) = this.inputs.get(KEY).filter(|input| {
                    input.entity_id() == input_id && input.read(cx).text() == previous
                }) else {
                    return;
                };
                match result {
                    Ok(Some(copy)) => {
                        let path = copy.accept();
                        input.update(cx, |input, cx| input.set_text(path, window, cx));
                        this.commit_accepted_input(KEY, window, cx);
                    }
                    Ok(None) => {}
                    Err(error) => this.message = Some(FormMessage::Raw(true, error)),
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_background_schema_keeps_picker_blend_and_frost_on_the_global_page() {
        let source = cliphost_core::settings_form::build_form(
            "global",
            &Default::default(),
            &Default::default(),
            &Default::default(),
            "",
            &Default::default(),
            &[],
        );
        let form = macos::project_schema("global", source);
        let fields = form["fields"].as_array().unwrap();
        let field = |key: &str| fields.iter().find(|field| field["key"] == key).unwrap();
        assert_eq!(kind(field(KEY)), Kind::ImageFile);
        assert!(field(KEY)["description"]
            .as_str()
            .unwrap()
            .contains("32 MiB"));
        let blend = field("WindowBackgroundBlend");
        assert_eq!(kind(blend), Kind::Slider);
        assert_eq!(blend["min"].as_f64(), Some(0.));
        assert_eq!(blend["max"].as_f64(), Some(100.));
        let frost = field("WindowBackgroundFrostedGlass");
        assert_eq!(kind(frost), Kind::Switch);
        assert!(frost["description"].as_str().unwrap().contains("GIF"));
        let mut index = SettingsSearchIndex::default();
        index_settings_schema(&mut index, "global", "", &form);
        for word in ["wallpaper", "壁纸"] {
            assert!(index
                .matches(word, &["global".into()])
                .iter()
                .any(|entry| entry.field_keys.contains(KEY)));
        }
    }

    #[test]
    fn macos_background_picker_is_single_cancelable_and_never_displays_a_path() {
        let path = PathBuf::from("/Users/Private/照片.png");
        assert_eq!(selection(None), Ok(None));
        assert_eq!(selection(Some(vec![path.clone()])), Ok(Some(path.clone())));
        assert!(selection(Some(vec![])).is_err());
        assert!(selection(Some(vec![path.clone(), path.clone()])).is_err());
        assert_ne!(label(""), label(path.to_str().unwrap()));
        assert_ne!(label(""), label("copy.gif"));
        assert!(!label(path.to_str().unwrap()).contains("Private"));
        let mut pending = FolderPickerRequests::default();
        let lease = pending.accept(KEY, false).unwrap();
        assert!(!pending.browse_enabled(KEY, false));
        assert!(pending.accept(KEY, false).is_none());
        pending.retire_key(KEY);
        assert_eq!(pending.finish(KEY, &lease), Some(false));
        let retry = pending.accept(KEY, false).unwrap();
        assert_eq!(pending.finish(KEY, &lease), None);
        assert_eq!(pending.finish(KEY, &retry), Some(true));
        let leaving = pending.accept(KEY, false).unwrap();
        pending.retire_all();
        assert_eq!(pending.finish(KEY, &leaving), Some(false));
    }
}
