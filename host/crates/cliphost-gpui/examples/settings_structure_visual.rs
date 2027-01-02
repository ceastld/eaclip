//! Debug-only rendering of the production SettingsWindow with disposable data.
//! No NativeHost, API listener, RPC, clipboard capture, hooks or login startup.

#[cfg(not(debug_assertions))]
fn main() {
    eprintln!("settings_structure_visual is available only in Debug builds.");
    std::process::exit(2);
}

#[cfg(debug_assertions)]
fn main() {
    if let Err(error) = fixture::run() {
        eprintln!("settings_structure_visual: {error:#}");
        std::process::exit(1);
    }
}

#[cfg(debug_assertions)]
mod fixture {
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::Arc,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    use anyhow::{anyhow, bail, ensure, Context as _, Result};
    use cliphost_core::{
        extra_settings::GlobalAppConfig,
        i18n::{set_language, LanguageMode},
        AppPaths, HostState,
    };
    use cliphost_gpui::{
        platform,
        preview::{DesignTokens, TOKENS_JSON},
        settings::SettingsWindow,
        DesignAssets,
    };
    use gpui::{
        AnyWindowHandle, AppContext, Application, MouseButton, PlatformInput, Timer, WindowHandle,
    };
    use serde_json::{json, Value};

    struct Options {
        dark: bool,
        width: f32,
        height: f32,
        default_size: bool,
        page: String,
        choice: Option<String>,
        tab_style: Option<String>,
        expand: Option<String>,
        query: Option<String>,
        scroll_y: f32,
        scroll_after_open: Option<f32>,
        language: LanguageMode,
        exit_after_ms: u64,
        report: Option<PathBuf>,
        super_menu_scenario: bool,
        clipboard_scenario: bool,
        fusion_scenario: bool,
        clipboard_only: bool,
        lan_enabled: bool,
        lan_running_fixture: bool,
    }

    impl Options {
        fn parse() -> Result<Option<Self>> {
            let mut options = Self {
                dark: false,
                default_size: false,
                width: 640.0,
                height: 600.0,
                page: "global".into(),
                choice: None,
                tab_style: None,
                expand: None,
                query: None,
                scroll_y: 0.0,
                scroll_after_open: None,
                language: LanguageMode::Chinese,
                exit_after_ms: 10_000,
                report: None,
                super_menu_scenario: false,
                clipboard_scenario: false,
                fusion_scenario: false,
                clipboard_only: false,
                lan_enabled: false,
                lan_running_fixture: false,
            };
            let mut args = std::env::args().skip(1);
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--theme" => {
                        options.dark = match args.next().as_deref() {
                            Some("light") => false,
                            Some("dark") => true,
                            _ => bail!("--theme requires light or dark"),
                        };
                    }
                    "--default-size" => options.default_size = true,
                    "--clipboard-only" if cfg!(all(windows, feature = "fusion")) => options.clipboard_only = true,
                    "--width" | "--height" => {
                        let value: f32 = args.next().context("size requires a value")?.parse()?;
                        if !value.is_finite() || !(400.0..=1600.0).contains(&value) {
                            bail!("window dimensions must be finite and between 400 and 1600 DIP");
                        }
                        if arg == "--width" {
                            options.width = value;
                        } else {
                            options.height = value;
                        }
                    }
                    "--page" => {
                        options.page =
                            args.next().context("--page requires a settings category")?;
                        if !matches!(
                            options.page.as_str(),
                            "global" | "trigger" | "trigger/gestures" | "trigger/window" | "trigger/keyboard" | "onboarding" | "quickPaste" | "clip" | "clip/image-menu" | "panel" | "user" | "menu_global" | "menu_file" | "textAction" | "deviceSync"
                                | "home" | "devices" | "lan" | "textActions" | "dataLocation" | "help" | "about"
                        ) && !(cfg!(all(windows, feature = "fusion")) && (matches!(options.page.as_str(),"trigger/capture" | "trigger/actions") ||
                            (options.page.starts_with("shot-") && cliphost_gpui::settings::settings_page_from_route(
                                &format!("/main/settings/{}", options.page)).is_some()))) {
                            bail!("--page requires global, trigger, trigger/keyboard, trigger/capture (fusion), trigger/gestures, trigger/window, onboarding, quickPaste, clip, panel, user, menu_global, menu_file, textAction, deviceSync, home, devices, lan, textActions, dataLocation, help or about");
                        }
                    }
                    "--scenario" => {
                        match args.next().as_deref() {
                            Some("super-menu") => options.super_menu_scenario = true,
                            Some("clipboard") => options.clipboard_scenario = true,
                            Some("fusion") if cfg!(all(windows, feature="fusion")) => options.fusion_scenario = true,
                            _ => bail!("--scenario requires super-menu, clipboard or fusion (fusion builds)"),
                        }
                    }
                    "--lan-enabled" => {
                        if !cfg!(windows) {
                            bail!("--lan-enabled requires Windows for socket-free adapter enumeration");
                        }
                        options.lan_enabled = true;
                    }
                    "--lan-running-fixture" => {
                        if !cfg!(windows) {
                            bail!("--lan-running-fixture requires Windows");
                        }
                        options.lan_running_fixture = true;
                    }
                    "--language" => {
                        options.language = match args.next().as_deref() {
                            Some("zh-CN") => LanguageMode::Chinese,
                            Some("en") => LanguageMode::English,
                            _ => bail!("--language requires zh-CN or en"),
                        };
                    }
                    "--expand" => options.expand = Some(args.next().context("--expand requires a field key")?),
                    "--query" => options.query = Some(args.next().context("--query requires a search term")?),
                    "--tab-style" => {
                        let style = args.next().context("--tab-style requires default, iconText or icons")?;
                        if !matches!(style.as_str(), "default" | "iconText" | "icons") {
                            bail!("--tab-style requires default, iconText or icons");
                        }
                        options.tab_style = Some(style);
                    }
                    "--choice" => {
                        options.choice =
                            Some(args.next().context("--choice requires a field key")?);
                    }
                    "--scroll-y" | "--scroll-after-open" => {
                        let value: f32 = args
                            .next()
                            .context("scroll requires a DIP value")?
                            .parse()?;
                        if !value.is_finite() || !(0.0..=20_000.0).contains(&value) {
                            bail!("scroll must be finite and between 0 and 20000 DIP");
                        }
                        if arg == "--scroll-y" {
                            options.scroll_y = value;
                        } else {
                            options.scroll_after_open = Some(value);
                        }
                    }
                    "--exit-after-ms" => {
                        options.exit_after_ms = args
                            .next()
                            .context("--exit-after-ms requires a value")?
                            .parse()?;
                        if !(10_000..=60_000).contains(&options.exit_after_ms) {
                            bail!("--exit-after-ms must be between 10000 and 60000");
                        }
                    }
                    "--report" => {
                        options.report =
                            Some(args.next().context("--report requires a path")?.into());
                    }
                    "--help" | "-h" => {
                        println!("settings_structure_visual --theme light|dark --language zh-CN|en --page home|shot-gallery|shot-tools|shot-pins|shot-capture|shot-quick-actions|shot-hotkeys|global|trigger|trigger/actions|trigger/keyboard|trigger/capture|trigger/gestures|trigger/window|onboarding|quickPaste|clip|panel|user|menu_global|menu_file|textAction|deviceSync|home|devices|lan|textActions|dataLocation|help|about [--default-size | --width 640 --height 600] --expand ClipListLayoutDensity --query font --choice ShowWindowLocation --scroll-y 300 --scroll-after-open 350 --exit-after-ms 10000 --report .tmp/report.json");
                        println!("--scenario fusion checks real workbench clicks and capture settings routes in one 1000x730 window.");
                        println!("--clipboard-only disables the capture module in the disposable Windows profile.");
                        println!("--tab-style default|iconText|icons seeds the disposable --page clip category editor.");
                        println!("--page clip --query Shift+Insert --choice UseShiftInsertToPasteProc or --query BlackList --choice BlackList opens a process picker with synthetic history.");
                        println!("--scenario clipboard probes the 900x640 Chinese clipboard settings with in-window clicks, keys and search.");
                        println!("--page clip/image-menu checks the shortcut to the clipboard image menu settings.");
                        println!("--scenario super-menu --page menu_global --exit-after-ms 20000 verifies real tab clicks, rapid navigation, a pixel wheel and retained forms across old menu routes.");
                        println!("--lan-enabled enables only this fresh disposable host's LAN configuration for pairing-code rendering; no network host or discovery service is started (Windows only).");
                        println!("--lan-running-fixture requires --lan-enabled and simulates only the running status flag, without a listener, to verify automatic pairing-code renewal.");
                        println!("Disposable settings; scroll offsets are positive DIP from the top. Optional own-HWND PrintWindow screenshots are written beside the report, whose parent must exist under this repository's .tmp.");
                        return Ok(None);
                    }
                    _ => bail!("unknown argument: {arg}"),
                }
            }
            if options.lan_running_fixture && !options.lan_enabled {
                bail!("--lan-running-fixture requires --lan-enabled");
            }
            if options.scroll_after_open.is_some() && options.choice.is_none() {
                bail!("--scroll-after-open requires --choice");
            }
            if options.fusion_scenario {
                ensure!(!options.clipboard_only && !options.super_menu_scenario && !options.clipboard_scenario &&
                    options.choice.is_none() && options.query.is_none() && options.expand.is_none());
                options.page = "home".into();
                options.language = LanguageMode::Chinese;
                options.default_size = false;
                options.width = 1000.;
                options.height = 730.;
                options.exit_after_ms = options.exit_after_ms.max(30_000);
            }
            if options.clipboard_scenario {
                ensure!(matches!(options.tab_style.as_deref(), None | Some("default")),
                    "The clipboard interaction scenario requires the default category layout");
                ensure!(!options.super_menu_scenario && options.choice.is_none() && options.query.is_none()
                    && options.expand.is_none() && options.scroll_y == 0.,
                    "Run the clipboard scenario on its own");
                options.page = "clip".into();
                options.language = LanguageMode::Chinese;
                options.default_size = false;
                options.width = 900.;
                options.height = 640.;
                options.exit_after_ms = options.exit_after_ms.max(16_000);
            }
            if options.super_menu_scenario {
                if options.page == "global" {
                    options.page = "menu_global".into();
                }
                if !matches!(
                    options.page.as_str(),
                    "menu_global" | "menu_file" | "textAction"
                ) || options.choice.is_some()
                    || options.scroll_after_open.is_some()
                    || options.scroll_y != 0.
                {
                    bail!("super-menu scenario requires a menu page and cannot combine dropdown/explicit scroll probes");
                }
                if options.exit_after_ms < 20_000 {
                    bail!("super-menu scenario requires --exit-after-ms >= 20000");
                }
            }
            if options.tab_style.is_some() && options.page != "clip" {
                bail!("--tab-style requires --page clip");
            }
            Ok(Some(options))
        }
    }

    fn isolated_root(repo: &Path) -> Result<PathBuf> {
        let tmp = repo.join(".tmp");
        fs::create_dir_all(&tmp)?;
        let tmp = tmp.canonicalize()?;
        if !tmp.starts_with(repo) || tmp == repo {
            bail!("repository .tmp must resolve within the repository");
        }
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = tmp.join(format!(
            "settings-structure-visual-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&root)?;
        Ok(root)
    }

    fn report_path(repo: &Path, root: &Path, given: Option<&Path>) -> Result<PathBuf> {
        let path = match given {
            Some(path) if path.is_absolute() => path.to_path_buf(),
            Some(path) => repo.join(path),
            None => root.join("diagnostics.json"),
        };
        let parent = path
            .parent()
            .context("report path has no parent")?
            .canonicalize()
            .context("report parent must already exist")?;
        if !parent.starts_with(repo.join(".tmp").canonicalize()?) {
            bail!("report must stay under this repository's .tmp");
        }
        let path = parent.join(path.file_name().context("report path has no file name")?);
        if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            bail!("report must be a regular local file");
        }
        Ok(path)
    }

    fn diagnostics(
        settings: &SettingsWindow,
        window: &gpui::Window,
        cx: &gpui::App,
        options: &Options,
        root: &Path,
        started: Instant,
        self_exit: bool,
    ) -> Value {
        #[cfg(windows)]
        let hwnd = platform::hwnd(window).ok().map(|value| value.0 as isize);
        #[cfg(not(windows))]
        let hwnd: Option<isize> = None;
        let viewport = window.viewport_size();
        json!({
            "fixture":"settings-structure-visual", "pid":std::process::id(), "hwnd":hwnd,
            "theme":if options.dark {"dark"} else {"light"}, "page":options.page,
            "language":if options.language == LanguageMode::English { "en" } else { "zh-CN" }, "dataRoot":root,
            "width":options.width, "height":options.height, "defaultSize":options.default_size,
            "viewport":{"width":f32::from(viewport.width),"height":f32::from(viewport.height)},
            "scaleFactor":window.scale_factor(), "elapsedMs":started.elapsed().as_millis(),
            "exitAfterMs":options.exit_after_ms, "selfExitRequested":self_exit,
            "debugOnly":true, "headless":cliphost_core::is_headless(),
            "nativeHost":false, "apiListener":false, "capture":false, "hooks":false,
            "rpc":false, "loginStartup":false, "focusRequested":false,
            "lanConfigEnabled":options.lan_enabled,
            "lanRunningSimulated":options.lan_running_fixture,
            "settings":settings.diagnostics(cx),
            "tabs":settings.tabs_visual_diagnostics(cx),
            "choiceKey":options.choice,
            "scenario":if options.super_menu_scenario { "super-menu" } else if options.clipboard_scenario { "clipboard" } else if options.fusion_scenario { "fusion" } else { "static" },
            "requestedScrollY":options.scroll_y,
            "requestedScrollAfterOpen":options.scroll_after_open,
            "choiceGeometry":settings.settings_choice_visual_diagnostics(cx),
            "native":native_report(window).unwrap_or_else(|error|json!({"error":error.to_string()})),
            "nativeError":platform::take_error(window).ok().flatten()
        })
    }

    // All coordinates target the test window in DIP. No global pointer or key injection.
    const FUSION_STEPS: &[(&str, Option<(f32, f32)>)] = &[
        ("home", None), ("shot-gallery", Some((270., 336.))),
        ("shot-gallery", Some((295., 188.))),
        ("shot-gallery#extend", Some((565., 188.))),
        ("shot-gallery#context", Some((295., 188.))),
        ("shot-gallery", Some((488., 74.))),
        ("shot-gallery#context", Some((895., 195.))),
        ("shot-gallery", Some((488., 74.))),
        ("shot-gallery", Some((255., 74.))), ("shot-gallery", Some((207., 74.))),
        ("shot-pins", Some((68., 139.))), ("shot-tools", None), ("shot-tools", Some((477., 73.))),
        ("trigger", Some((68., 217.))),
        // Expand "Select, copy & save", adopt the recent folder, then collapse it.
        ("trigger", Some((951., 363.))), ("trigger#recent", Some((734., 455.))),
        ("trigger", Some((951., 363.))),
        ("shot-capture", Some((68., 279.))),
        ("shot-pin#tab", None), ("shot-ocr#right", None),
        ("shot-translation#tab", None), ("shot-save#wheel", None),
        ("shot-capture#tab", None), ("shot-capture#entry", None),
        ("shot-toolbar#customize", None), ("shot-capture", Some((235., 69.))), ("shot-save", None),
        ("shot-help", None), ("shot-capture", Some((235., 69.))), ("shot-hotkeys", None),
        // Switch list filters without changing the retained trigger form.
        ("trigger", Some((235., 69.))), ("trigger", Some((311., 113.))),
        ("trigger", Some((237., 113.))), ("shot-hotkeys", Some((310., 69.))),
        ("trigger", Some((235., 69.))),
        ("dataLocation", None), ("shot-gallery", None),
        // Recordings, More, New and Tools. Dismiss each popup inside our own toolbar.
        ("shot-gallery", Some((352., 74.))),
        ("shot-gallery", Some((963., 74.))), ("shot-gallery", Some((470., 74.))),
        ("shot-gallery", Some((905., 74.))), ("shot-gallery", Some((470., 74.))),
        ("shot-gallery", Some((831., 74.))), ("shot-gallery", Some((470., 74.))),
        ("home", Some((70., 69.))),
        ("home#off", Some((395., 80.))),
        ("home#on", Some((395., 80.))),
    ];

    const MENU_SECTIONS: [&str; 5] = ["general", "items", "windows", "files", "text-actions"];
    const MENU_STEPS: [(&str, &str); 10] = [
        ("tab", "general"),
        ("tab", "items"),
        ("tab", "windows"),
        ("tab", "files"),
        ("tab", "text-actions"),
        ("rapid", "items"),
        ("wheel", "text-actions"),
        ("route", "files"),
        ("route", "text-actions"),
        ("route", "general"),
    ];

    #[derive(Default)]
    struct SuperMenuScenario {
        step: usize,
        waiting_since: Option<Instant>,
        last_scroll_top: Option<f64>,
        stable_polls: usize,
        wheel_before: Option<f64>,
        entities: serde_json::Map<String, Value>,
        manager_verified: bool,
        cases: Vec<Value>,
        error: Option<String>,
        complete: bool,
    }

    fn measured_bounds(value: &Value) -> Result<(f32, f32, f32, f32)> {
        let coordinate = |key: &str| -> Result<f32> {
            let value = value[key]
                .as_f64()
                .with_context(|| format!("Missing {key} in painted bounds"))?
                as f32;
            ensure!(value.is_finite(), "Non-finite painted coordinate");
            Ok(value)
        };
        let bounds = (
            coordinate("x")?,
            coordinate("y")?,
            coordinate("width")?,
            coordinate("height")?,
        );
        ensure!(
            bounds.2 > 0. && bounds.3 >= 0.,
            "Painted marker must have a width and non-negative height"
        );
        Ok(bounds)
    }

    fn finite_bounds(value: &Value) -> Result<(f32, f32, f32, f32)> {
        let bounds = measured_bounds(value)?;
        ensure!(
            bounds.3 > 0.,
            "Painted interactive bounds must have positive area"
        );
        Ok(bounds)
    }

    fn dispatch_click(
        handle: WindowHandle<SettingsWindow>,
        at: (f32, f32),
        cx: &mut impl AppContext,
    ) -> Result<()> {
        dispatch_pointer(handle, at, MouseButton::Left, false, cx)
    }

    fn dispatch_pointer(
        handle: WindowHandle<SettingsWindow>, at: (f32, f32), button: MouseButton,
        control: bool, cx: &mut impl AppContext,
    ) -> Result<()> {
        AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
            let position = gpui::point(gpui::px(at.0), gpui::px(at.1));
            let modifiers = gpui::Modifiers { control, ..Default::default() };
            window.dispatch_input(
                PlatformInput::MouseMove(gpui::MouseMoveEvent {
                    position,
                    ..Default::default()
                }),
                cx,
            );
            window.dispatch_input(
                PlatformInput::MouseDown(gpui::MouseDownEvent {
                    position,
                    button, modifiers,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            window.dispatch_input(
                PlatformInput::MouseUp(gpui::MouseUpEvent {
                    position,
                    button, modifiers,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        })?;
        Ok(())
    }

    const CLIPBOARD_STEPS: usize = 31;
    const CLIPBOARD_SECTIONS: [&str; 5] = ["history", "copy", "paste", "display", "privacy"];

    // The active tab changes as soon as a jump is requested. Wait for the actual
    // painted heading as well, including the clamped target near the bottom.
    fn clipboard_anchor_ready(settings: &Value, target: &str, wheel: bool) -> Result<bool> {
        let menu = &settings["clipboardSections"];
        if settings["activeCategory"] != "clip" || settings["query"] != ""
            || settings["clipboardPage"] != target || menu["activeSection"] != target
            || !menu["pendingSection"].is_null() || !menu["scrollBounds"].is_object()
        {
            return Ok(false);
        }
        let sections = menu["sections"].as_array().context("Missing clipboard sections")?;
        ensure!(sections.iter().map(|section| section["id"].as_str()).eq(CLIPBOARD_SECTIONS.map(Some)),
            "Unexpected clipboard tabs or order: {sections:?}");
        if sections.iter().any(|section| !section["bounds"].is_object() || !section["navBounds"].is_object()) {
            return Ok(false);
        }
        let viewport = finite_bounds(&menu["scrollBounds"])?;
        let top = menu["scrollTop"].as_f64().context("Missing clipboard scroll position")?;
        let maximum = menu["maximumScrollTop"].as_f64().context("Missing clipboard scroll range")?;
        ensure!(maximum > 0. && top >= -2. && top <= maximum + 2., "Invalid clipboard scroll range");
        let expected = if wheel {
            maximum
        } else {
            let section = sections.iter().find(|section| section["id"] == target)
                .context("Missing clipboard heading")?;
            let heading = measured_bounds(&section["bounds"])?;
            let inset = menu["anchorInset"].as_f64().context("Missing clipboard heading inset")?;
            (top + f64::from(heading.1 - viewport.1) - inset).clamp(0., maximum)
        };
        Ok((top - expected).abs() <= 2.)
    }

    fn clipboard_sidebar_point(settings: &Value, row: usize) -> Result<(f32, f32)> {
        let pages = settings["sidebarPages"].as_array().context("Missing sidebar")?;
        let preceding = pages.iter().position(|id| id == "clip").context("Missing clipboard entry")?;
        ensure!(!pages.iter().any(|id| id == "quickPaste"), "Quick paste must only be a child entry");
        // Title bar, padding, preceding workspace rows, Basics heading and row centre.
        Ok((72., 44. + 6. + (preceding + row) as f32 * 31. + 28. + 15.))
    }

    // Only dispatch to this non-activating fixture. No global input or clipboard is involved.
    fn clipboard_step(
        step: usize, entity: &mut Option<u64>, handle: WindowHandle<SettingsWindow>,
        value: &Value, cx: &mut impl AppContext,
    ) -> Result<bool> {
        #[cfg(windows)]
        ensure!(value["native"]["noActivate"] == true && value["native"]["isForeground"] == false);
        let settings = &value["settings"];
        let tabs = &value["tabs"];
        if settings["schemaLoading"] == true || settings["leaving"] == true
            || (step == 0 && !tabs["body"].is_object())
        {
            return Ok(false);
        }
        let menu = &settings["clipboardSections"];
        let id = settings["formEntityIds"]["clip"].as_u64().context("Missing retained clipboard form")?;
        ensure!(*entity.get_or_insert(id) == id, "Clipboard navigation recreated its form");
        let fields = settings["visibleClipKeys"].as_array().context("Missing clipboard projection")?;
        let has = |key: &str| fields.iter().any(|field| field == key);
        let key = |name: &str, cx: &mut _| AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
            let keystroke = gpui::Keystroke::parse(name).expect("valid fixture keystroke");
            window.dispatch_input(PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: keystroke.clone(), is_held: false,
            }), cx);
            window.dispatch_input(PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }), cx);
        });
        let page = &settings["clipboardPage"];
        let target = match step {
            0 | 22 | 29 => Some("history"),
            17 => Some("copy"),
            18 | 20 => Some("paste"),
            19 => Some("display"),
            21 | 23 | 25 => Some("privacy"),
            _ => None,
        };
        if let Some(target) = target {
            if !clipboard_anchor_ready(settings, target, step == 23)? {
                return Ok(false);
            }
            for key in ["FilterItems", "MaxItemSize", "ClipListTabMode", "ShowCopyMessage",
                "TextProcessExpresstion", "PlainTextPasteByDefault", "ClipListExecuteMode",
                "DismissBehavior", "ClipListLayoutDensity", "BlackList", "MaskSensitiveText"] {
                ensure!(has(key), "Missing {key} in continuous clipboard page at {target}");
            }
            ensure!(!fields.iter().any(|field| field.as_str().is_some_and(|key| key.starts_with("ImageMenu"))),
                "Image menu controls leaked into the continuous clipboard page");
        }
        let editor = || -> Result<_> {
            let bounds = finite_bounds(&tabs["body"])?;
            ensure!(tabs["visibleEditors"] == 1 && (bounds.3 - 54.).abs() <= 1.,
                "Expected a single editor under the category strip: {tabs}");
            Ok(bounds)
        };
        match step {
            0 => {
                ensure!(tabs["tabMode"] == "default");
                ensure!(tabs["rows"] == 6 && tabs["selected"] == 0 && tabs["dirty"] == false,
                    "Expected six categories with the first selected: {tabs}");
                let (x, y, _, _) = editor()?;
                dispatch_click(handle, (x + 55., y - 19.), cx)?; // Text
            }
            1 => {
                ensure!(tabs["selected"] == 1 && tabs["dirty"] == false, "Select Text: {tabs}");
                key("right", cx)?;
            }
            2 => {
                ensure!(tabs["selected"] == 2 && tabs["dirty"] == false, "Select Rich Text: {tabs}");
                key("left", cx)?;
            }
            3 => {
                ensure!(tabs["selected"] == 1 && tabs["dirty"] == false, "Return to Text: {tabs}");
                let (x, y, _, _) = editor()?;
                // Start dragging the unselected Rich Text chip. Let GPUI paint the drag
                // before moving over the drop target in the next frame.
                AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
                    let position = gpui::point(gpui::px(x + 110.), gpui::px(y - 19.));
                    window.dispatch_input(PlatformInput::MouseMove(gpui::MouseMoveEvent {
                        position, ..Default::default()
                    }), cx);
                    window.dispatch_input(PlatformInput::MouseDown(gpui::MouseDownEvent {
                        position, button: MouseButton::Left, click_count: 1, ..Default::default()
                    }), cx);
                    window.dispatch_input(PlatformInput::MouseMove(gpui::MouseMoveEvent {
                        position: gpui::point(gpui::px(x + 98.), position.y),
                        pressed_button: Some(MouseButton::Left), ..Default::default()
                    }), cx);
                })?;
            }
            4 => {
                let (x, y, _, _) = editor()?;
                // Drop before the first icon, on its left half.
                AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
                    let position = gpui::point(gpui::px(x + 12.), gpui::px(y - 19.));
                    window.dispatch_input(PlatformInput::MouseMove(gpui::MouseMoveEvent {
                        position, pressed_button: Some(MouseButton::Left), ..Default::default()
                    }), cx);
                    window.dispatch_input(PlatformInput::MouseUp(gpui::MouseUpEvent {
                        position, button: MouseButton::Left, click_count: 1, ..Default::default()
                    }), cx);
                })?;
            }
            5 => {
                ensure!(tabs["rows"] == 6 && tabs["selected"] == 0 && tabs["dirty"] == true,
                    "Drag must select the moved category at the front: {tabs}");
                let (x, y, w, _) = editor()?;
                dispatch_click(handle, (x + w - 45., y - 19.), cx)?; // Add tab
            }
            6 => {
                ensure!(tabs["dirty"] == true && tabs["rows"] == 7 && tabs["selected"] == 6,
                    "New tab must be selected: {tabs}");
                key("alt-left", cx)?;
            }
            7 => {
                ensure!(tabs["selected"] == 5, "Move the new tab left: {tabs}");
                key("alt-right", cx)?;
            }
            8 => {
                ensure!(tabs["selected"] == 6, "Move the new tab right: {tabs}");
                let (x, y, w, _) = editor()?;
                dispatch_click(handle, (x + w - 80., y + 27.), cx)?; // Selected tab type
            }
            9 => {
                ensure!(tabs["popup"] == true && tabs["selected"] == 6, "Type menu: {tabs}");
                key("escape", cx)?;
            }
            10 => {
                ensure!(tabs["popup"] == false);
                let (x, y, w, _) = editor()?;
                dispatch_click(handle, (x + w - 14., y + 27.), cx)?; // More
            }
            11 => {
                ensure!(tabs["popup"] == true, "Missing tab menu: {tabs}");
                key("end", cx)?;
            }
            12 => key("enter", cx)?, // Remove the new tab
            13 => {
                ensure!(tabs["rows"] == 6 && tabs["selected"] == 5 && tabs["undo"] == "removed",
                    "The previous tab should be visible after removal: {tabs}");
                let (x, y, w, h) = editor()?;
                dispatch_click(handle, (x + w - 26., y + h + 16.), cx)?; // Undo
            }
            14 => {
                ensure!(tabs["rows"] == 7 && tabs["selected"] == 6 && tabs["undo"].is_null(),
                    "Undo should show the restored tab: {tabs}");
                let (x, y, w, _) = editor()?;
                dispatch_click(handle, (x + w - 40., y - 74.), cx)?; // Icons only
            }
            15 => {
                ensure!(tabs["tabMode"] == "icons" && tabs["dirty"] == true
                    && tabs["rows"] == 7 && tabs["selected"] == 6, "Style lost a draft: {tabs}");
                let (x, y, w, _) = editor()?;
                dispatch_click(handle, (x + w - 130., y - 74.), cx)?; // Icon and text
            }
            16 => {
                ensure!(tabs["tabMode"] == "iconText" && tabs["dirty"] == true
                    && tabs["rows"] == 7 && tabs["selected"] == 6, "Style lost a draft: {tabs}");
                return dispatch_tab(handle, menu, "copy", cx);
            }
            17 | 18 => key("right", cx)?, // Paste, then Display
            19 => key("left", cx)?, // Back to Paste
            20 => key("end", cx)?,
            21 => key("home", cx)?,
            22 => {
                let (x, y, w, h) = finite_bounds(&menu["scrollBounds"])?;
                ensure!(menu["scrollTop"].as_f64().is_some_and(|top| top.abs() <= 2.));
                dispatch_wheel(handle, (x + w / 2., y + h / 2.), (0., -20_000.), cx)?;
            }
            23 => {
                key(if cfg!(target_os = "macos") { "cmd-f" } else { "ctrl-f" }, cx)?;
                handle.update(cx, |view, window, cx| view.reveal_settings_visual(None, Some("纯文本"), window, cx))?;
            }
            24 => {
                ensure!(settings["query"] == "纯文本" && fields.len() == 1 && has("PlainTextPasteByDefault"),
                    "Search must isolate the paste preference: {fields:?}");
                key("escape", cx)?;
            }
            25 => dispatch_click(handle, clipboard_sidebar_point(settings, 1)?, cx)?, // Quick paste
            26 => {
                ensure!(settings["activeCategory"] == "quickPaste" && settings["formEntityIds"]["quickPaste"].is_number(),
                    "Quick paste must open its own settings and retain the clipboard form");
                dispatch_click(handle, clipboard_sidebar_point(settings, 2)?, cx)?; // Image menu
            }
            27 => {
                ensure!(settings["activeCategory"] == "clip" && page == "image-menu"
                    && has("ImageMenuCopyGif") && fields.iter().all(|field|
                        field.as_str().is_some_and(|key| key.starts_with("ImageMenu"))),
                    "Expected only image menu controls, found {fields:?}");
                ensure!(settings["scrollOffsetY"].as_f64().is_some_and(|y| y.abs() < 1.));
                dispatch_wheel(handle, (490., 350.), (0., -180.), cx)?;
            }
            28 => {
                if !settings["scrollOffsetY"].as_f64().is_some_and(|y| y < -1.) {
                    return Ok(false);
                }
                dispatch_click(handle, clipboard_sidebar_point(settings, 0)?, cx)?; // Parent
            }
            29 => {
                ensure!(tabs["rows"] == 7 && tabs["selected"] == 6 && tabs["dirty"] == true,
                    "Switching destinations must retain the draft: {tabs}");
                let (x, y, w, h) = editor()?;
                dispatch_click(handle, (x + w - 90., y + h + 24.), cx)?; // Cancel draft
            }
            30 => ensure!(tabs["rows"] == 6 && tabs["dirty"] == false && tabs["tabMode"] == "iconText",
                "Cancelling the category draft must keep the saved style: {tabs}"),
            _ => unreachable!(),
        }
        Ok(true)
    }

    fn dispatch_wheel(
        handle: WindowHandle<SettingsWindow>,
        at: (f32, f32),
        delta: (f32, f32),
        cx: &mut impl AppContext,
    ) -> Result<()> {
        AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
            let position = gpui::point(gpui::px(at.0), gpui::px(at.1));
            window.dispatch_input(
                PlatformInput::MouseMove(gpui::MouseMoveEvent {
                    position,
                    ..Default::default()
                }),
                cx,
            );
            window.dispatch_input(
                PlatformInput::ScrollWheel(gpui::ScrollWheelEvent {
                    position,
                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                        gpui::px(delta.0),
                        gpui::px(delta.1),
                    )),
                    touch_phase: gpui::TouchPhase::Moved,
                    ..Default::default()
                }),
                cx,
            );
        })?;
        Ok(())
    }

    fn dispatch_tab(
        handle: WindowHandle<SettingsWindow>,
        menu: &Value,
        id: &str,
        cx: &mut impl AppContext,
    ) -> Result<bool> {
        let section = menu["sections"]
            .as_array()
            .context("Missing painted sections")?
            .iter()
            .find(|section| section["id"] == id)
            .context("Missing requested tab")?;
        let (x, y, width, height) = finite_bounds(&section["navBounds"])?;
        let (scroll_x, scroll_y, scroll_width, scroll_height) =
            finite_bounds(&menu["navScrollBounds"])?;
        let centre = (x + width / 2., y + height / 2.);
        ensure!(
            centre.1 >= scroll_y && centre.1 <= scroll_y + scroll_height,
            "Tab is outside its navigation viewport vertically"
        );
        if centre.0 < scroll_x || centre.0 > scroll_x + scroll_width {
            // Enter the real tab keyboard handler through a visible tab, then
            // let its reveal behavior paint fresh hitboxes before clicking.
            let visible = menu["sections"]
                .as_array()
                .unwrap()
                .iter()
                .find_map(|section| {
                    let bounds = finite_bounds(&section["navBounds"]).ok()?;
                    let point = (bounds.0 + bounds.2 / 2., bounds.1 + bounds.3 / 2.);
                    (point.0 >= scroll_x && point.0 <= scroll_x + scroll_width).then_some(point)
                })
                .context("No visible navigation tab can receive focus")?;
            dispatch_click(handle, visible, cx)?;
            let index = menu["sections"].as_array().unwrap().iter()
                .position(|candidate| candidate["id"] == id)
                .context("Missing tab in overflow navigation")?;
            AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
                for key in std::iter::once("home").chain(std::iter::repeat_n("right", index)) {
                    window.dispatch_input(
                        PlatformInput::KeyDown(gpui::KeyDownEvent {
                            keystroke: gpui::Keystroke {
                                key: key.into(),
                                ..Default::default()
                            },
                            is_held: false,
                        }),
                        cx,
                    );
                }
            })?;
            return Ok(false);
        }
        dispatch_click(handle, centre, cx)?;
        Ok(true)
    }

    impl SuperMenuScenario {
        fn report(&self) -> Value {
            json!({"requested":true,"managerVerified":self.manager_verified,"complete":self.complete,"passed":self.complete && self.error.is_none(),
                "completedSteps":self.step,"expectedSteps":MENU_STEPS.len(),"cases":self.cases,"error":self.error,
                "dispatch":"own-window GPUI MouseDown/MouseUp and pixel ScrollWheel; no system input",
                "retainedFormEntityIds":self.entities})
        }

        fn tick(
            &mut self,
            handle: WindowHandle<SettingsWindow>,
            value: &Value,
            report: &Path,
            cx: &mut impl AppContext,
        ) -> Result<()> {
            if self.complete || self.error.is_some() {
                return Ok(());
            }
            let settings = &value["settings"];
            let menu = &settings["superMenu"];
            // The textAction deep link opens the full manager. Check the retained
            // editor, then click its breadcrumb and verify the original anchor below.
            if settings["textActionsManager"] == true && self.waiting_since.is_some() {
                ensure!(MENU_STEPS[self.step] == ("route", "text-actions"));
                ensure!(settings["superMenuActionsExpanded"] == true
                    && settings["formEntityIds"]["textAction"].is_number()
                    && menu["pendingSection"].is_null(), "Expected a settled text actions manager");
                if !self.manager_verified {
                    let previous = self.cases.last().context("Missing parent menu")?;
                    let (x, y, _, height) = finite_bounds(&previous["superMenu"]["navScrollBounds"])?;
                    dispatch_click(handle, (x + 40., y + height / 2.), cx)?;
                    self.manager_verified = true;
                }
                return Ok(());
            }
            if value["elapsedMs"].as_u64().unwrap_or_default() < 1000
                || settings["schemaLoading"] == true
                || menu["sections"]
                    .as_array()
                    .is_none_or(|sections| sections.len() != MENU_SECTIONS.len())
                || !menu["scrollBounds"].is_object()
                || !menu["navScrollBounds"].is_object()
                || menu["sections"].as_array().unwrap().iter().any(|section| {
                    !section["bounds"].is_object() || !section["navBounds"].is_object()
                })
            {
                return Ok(());
            }
            #[cfg(windows)]
            ensure!(
                value["native"]["noActivate"] == true && value["native"]["isForeground"] == false,
                "Scenario window must remain non-activating"
            );
            ensure!(
                settings["activeCategory"] == "menu_global",
                "Merged menu routes must stay in the menu_global category"
            );
            for id in MENU_SECTIONS {
                let section = menu["sections"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|section| section["id"] == id)
                    .with_context(|| format!("Missing long-page section {id}"))?;
                measured_bounds(&section["bounds"])?;
                finite_bounds(&section["navBounds"])?;
            }
            let viewport = finite_bounds(&menu["scrollBounds"])?;
            let ids = settings["formEntityIds"]
                .as_object()
                .context("Missing retained form entity diagnostics")?;
            ensure!(
                ids.contains_key("menu_global") && ids.contains_key("menu_file"),
                "Long page must retain both menu form entities"
            );
            for id in ["menu_global", "menu_file", "textAction"] {
                if let Some(entity) = ids.get(id) {
                    ensure!(entity.as_u64().is_some(), "Form entity id must be numeric");
                    if let Some(previous) = self.entities.get(id) {
                        ensure!(
                            previous == entity,
                            "Navigating recreated the {id} form entity"
                        );
                    } else {
                        self.entities.insert(id.into(), entity.clone());
                    }
                }
            }
            let top = menu["scrollTop"]
                .as_f64()
                .context("Missing positive scrollTop")?;
            let maximum = menu["maximumScrollTop"]
                .as_f64()
                .context("Missing maximum scrollTop")?;
            ensure!(
                top.is_finite() && top >= -2. && top <= maximum + 2.,
                "Scroll is outside its real range"
            );
            let (kind, target) = MENU_STEPS[self.step];
            if self.waiting_since.is_none() {
                match kind {
                    "tab" => {
                        if !dispatch_tab(handle, menu, target, cx)? {
                            return Ok(());
                        }
                    }
                    "rapid" => {
                        // Bring the leading tabs into the real overflow viewport
                        // before sending their clicks in one event batch.
                        let nav = finite_bounds(&menu["navScrollBounds"])?;
                        let leading_visible = ["general", "items"].iter().all(|id| {
                            menu["sections"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .find(|section| section["id"] == *id)
                                .and_then(|section| finite_bounds(&section["navBounds"]).ok())
                                .is_some_and(|bounds| {
                                    let centre = bounds.0 + bounds.2 / 2.;
                                    centre >= nav.0 && centre <= nav.0 + nav.2
                                })
                        });
                        if !leading_visible {
                            let _ = dispatch_tab(handle, menu, "general", cx)?;
                            return Ok(());
                        }
                        for id in ["general", "items", "general", "items"] {
                            ensure!(
                                dispatch_tab(handle, menu, id, cx)?,
                                "Rapid-click tabs must be visible together"
                            );
                        }
                    }
                    "wheel" => {
                        self.wheel_before = Some(top);
                        dispatch_wheel(
                            handle,
                            (viewport.0 + viewport.2 / 2., viewport.1 + viewport.3 / 2.),
                            (0., -20_000.),
                            cx,
                        )?;
                    }
                    "route" => {
                        let page = match target {
                            "files" => "menu_file",
                            "text-actions" => "textAction",
                            _ => "menu_global",
                        };
                        handle.update(cx, |settings, window, cx| {
                            settings.set_route(&format!("/main/settings/{page}"), window, cx)
                        })?;
                    }
                    _ => unreachable!(),
                }
                self.waiting_since = Some(Instant::now());
                self.last_scroll_top = None;
                self.stable_polls = 0;
                return Ok(());
            }
            if self
                .last_scroll_top
                .is_some_and(|previous| (top - previous).abs() <= 0.5)
            {
                self.stable_polls += 1;
            } else {
                self.stable_polls = 0;
            }
            self.last_scroll_top = Some(top);
            if menu["activeSection"] != target
                || !menu["pendingSection"].is_null()
                || self.stable_polls < 2
                || self.waiting_since.unwrap().elapsed() < Duration::from_millis(500)
            {
                return Ok(());
            }
            if kind == "wheel" {
                ensure!(
                    top > self.wheel_before.unwrap_or(top) + 1. && (maximum - top).abs() <= 2.,
                    "Body wheel must reach the last section and change actual offset"
                );
            } else {
                let section = menu["sections"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|section| section["id"] == target)
                    .unwrap();
                let heading = measured_bounds(&section["bounds"])?;
                let inset = menu["anchorInset"]
                    .as_f64()
                    .context("Missing real section anchor inset")?;
                let expected = (top + f64::from(heading.1 - viewport.1) - inset).clamp(0., maximum);
                ensure!(
                    (top - expected).abs() <= 2.,
                    "Navigation did not settle at the requested real section heading"
                );
            }
            if kind == "route" && target == "text-actions" {
                ensure!(
                    self.manager_verified && ids.contains_key("textAction") && settings["textActionsManager"] == false,
                    "Old textAction route must open the retained manager and return to the text-actions heading"
                );
            }
            let stem = report
                .file_stem()
                .and_then(|name| name.to_str())
                .context("Invalid report filename")?;
            let image = report.with_file_name(format!(
                "{stem}.menu-{:02}-{kind}-{target}.png",
                self.step + 1
            ));
            let screenshot = capture(value["hwnd"].as_i64().unwrap_or_default() as isize, &image)?;
            #[cfg(windows)]
            ensure!(
                screenshot["nonuniform"] == true,
                "Menu scenario capture contains no rendered detail"
            );
            self.cases.push(json!({"step":self.step + 1,"kind":kind,"target":target,
                "superMenu":menu,"formEntityIds":ids,"superMenuActionsExpanded":settings["superMenuActionsExpanded"],
                "screenshot":screenshot,"native":value["native"]}));
            self.step += 1;
            self.complete = self.step == MENU_STEPS.len();
            self.waiting_since = None;
            Ok(())
        }
    }

    #[cfg(windows)]
    fn native_report(window: &gpui::Window) -> Result<Value> {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE,
        };
        let hwnd = platform::hwnd(window).map_err(|error| anyhow!(error))?;
        unsafe {
            Ok(json!({
                "isForeground":GetForegroundWindow() == hwnd,
                "noActivate":GetWindowLongPtrW(hwnd,GWL_EXSTYLE) & WS_EX_NOACTIVATE.0 as isize != 0,
            }))
        }
    }

    #[cfg(not(windows))]
    fn native_report(_: &gpui::Window) -> Result<Value> {
        Ok(json!({"supported":false}))
    }

    // Reads this fixture's client HWND only, after releasing the GPUI borrow.
    #[cfg(windows)]
    fn capture(hwnd_value: isize, path: &Path) -> Result<Value> {
        use windows::Win32::{
            Foundation::{HWND, RECT},
            Graphics::Gdi::*,
            UI::WindowsAndMessaging::GetWindowThreadProcessId,
        };
        #[link(name = "user32")]
        extern "system" {
            #[link_name = "PrintWindow"]
            fn print_window(hwnd: HWND, hdc: HDC, flags: u32) -> i32;
        }
        let hwnd = HWND(hwnd_value as *mut std::ffi::c_void);
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != std::process::id() {
                bail!("capture requires this fixture's own HWND");
            }
            let mut rect = RECT::default();
            windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect)?;
            let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
            if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
                bail!("invalid capture size");
            }
            let source = GetDC(Some(hwnd));
            if source.is_invalid() {
                bail!("GetDC failed");
            }
            let dc = CreateCompatibleDC(Some(source));
            let bitmap = CreateCompatibleBitmap(source, width, height);
            if dc.is_invalid() || bitmap.is_invalid() {
                if !dc.is_invalid() {
                    let _ = DeleteDC(dc);
                }
                if !bitmap.is_invalid() {
                    let _ = DeleteObject(bitmap.into());
                }
                ReleaseDC(Some(hwnd), source);
                bail!("cannot allocate capture bitmap");
            }
            let previous = SelectObject(dc, bitmap.into());
            let printed = print_window(hwnd, dc, 3) != 0;
            SelectObject(dc, previous);
            let mut pixels = vec![0u8; width as usize * height as usize * 4];
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let rows = if printed {
                GetDIBits(
                    dc,
                    bitmap,
                    0,
                    height as u32,
                    Some(pixels.as_mut_ptr().cast()),
                    &mut info,
                    DIB_RGB_COLORS,
                )
            } else {
                0
            };
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            ReleaseDC(Some(hwnd), source);
            if !printed || rows != height {
                bail!("PrintWindow/GetDIBits failed (printed={printed}, rows={rows})");
            }
            let first = [pixels[0], pixels[1], pixels[2]];
            let nonuniform = pixels.chunks_exact(4).any(|pixel| pixel[..3] != first);
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
                pixel[3] = 255;
            }
            image::save_buffer(
                path,
                &pixels,
                width as u32,
                height as u32,
                image::ColorType::Rgba8,
            )?;
            Ok(json!({
                "method":"PrintWindow(PW_CLIENTONLY|PW_RENDERFULLCONTENT)","path":path,
                "width":width,"height":height,"supported":nonuniform,"nonuniform":nonuniform,
                "desktopRead":false,"inputInjected":false,"activationRequested":false,
            }))
        }
    }

    #[cfg(not(windows))]
    fn capture(_: isize, _: &Path) -> Result<Value> {
        Ok(json!({"supported":false}))
    }

    pub fn run() -> Result<()> {
        let Some(options) = Options::parse()? else {
            return Ok(());
        };
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()?;
        let root = isolated_root(&repo)?;
        let report = report_path(&repo, &root, options.report.as_deref())?;
        #[cfg(all(windows, feature = "fusion"))]
        {
            // Never load the daily library or send requests to a running resident.
            std::env::set_var("RUSTSHOT_DATA_DIR", root.join("capture"));
            std::env::set_var("RUSTSHOT_QA_NO_RESIDENT_NOTIFY", "1");
            if let Some(paths) = std::env::var_os("EACLIP_PREVIEW_IMAGES") {
                rustshot::embedded_view::seed_preview(&std::env::split_paths(&paths).collect::<Vec<_>>())
                    .map_err(|err| anyhow!(err.to_string()))?;
            }
            if options.fusion_scenario {
                fs::create_dir_all(root.join("capture"))?;
                fs::write(root.join("capture/save.json"), serde_json::to_vec(&json!({
                    "schema_version": 1,
                    "recent_directories": [root.join("last-save")],
                }))?)?;
            }
        }
        let paths = AppPaths::from_data_root(root.clone());
        fs::create_dir(&paths.configs)?;
        let config = GlobalAppConfig {
            ui_theme_mode: if options.dark { "dark" } else { "light" }.into(),
            ui_language: if options.language == LanguageMode::English {
                "en"
            } else {
                "zh-CN"
            }
            .into(),
            launch_at_startup: false,
            window_background_frosted_glass: false,
            ..GlobalAppConfig::default()
        };
        fs::write(
            paths.configs.join("GlobalConfig.json"),
            serde_json::to_vec_pretty(&config)?,
        )?;
        // Set this before HostState::open: every OS monitor/hotkey/startup entry
        // has a headless guard. Explicit AppPaths never resolves product data.
        cliphost_core::force_headless(true);
        set_language(options.language);
        let process_choice = options.choice.as_deref()
            .filter(|key| matches!(*key, "UseShiftInsertToPasteProc" | "BlackList"));
        if process_choice.is_some() {
            // Give the picker a stable recency order without inspecting the desktop.
            let store = cliphost_core::AppStore::open(&paths.db)?;
            let now = chrono::Utc::now();
            for (index, source) in [
                "Cursor", "Code", "WeChat", "WindowsTerminal", "notepad", "chrome",
                "explorer", "msedge", "Obsidian", "pwsh", "Code - Insiders",
            ].into_iter().enumerate() {
                let mut clip = cliphost_core::ClipRecord::new_text(source, source);
                clip.create_time = now - chrono::Duration::minutes(index as i64);
                clip.update_time = clip.create_time;
                store.insert_clip(&clip, true)?;
            }
        }
        // The data page also queries the sidecar and legacy locations. Keep
        // those lookups inside the disposable root.
        let host = if matches!(options.page.as_str(), "dataLocation" | "help" | "about") {
            HostState::open_isolated_visual(paths, 29065)
        } else {
            HostState::open(paths, 29065)
        };
        let host = Arc::new(host.map_err(|error| anyhow!(error))?);
        #[cfg(all(windows, feature = "fusion"))]
        if options.clipboard_only {
            host.set_capture_enabled(false).map_err(anyhow::Error::msg)?;
        }
        if let Some(key) = process_choice {
            host.settings_form_update(&json!({"configId":"clip","values":{(key):"Cursor"}}))
                .map_err(anyhow::Error::msg)?;
        }
        if let Some(style) = options.tab_style.as_deref() {
            host.settings_form_update(&json!({"configId":"clip","values":{"ClipListTabMode":style}}))
                .map_err(anyhow::Error::msg)?;
            if host.config_get()["clipListTabMode"].as_str() != Some(style) {
                bail!("ClipListTabMode did not round-trip through the disposable settings form");
            }
        }
        if options.lan_enabled {
            // This fresh root has no peers or queued messages. Changing its
            // configuration never starts NativeHost or HTTP/UDP discovery;
            // Windows status reads enumerate adapters without a probe socket.
            let status = host
                .lan_config_update(&json!({"enabled":true}))
                .map_err(|error| anyhow!(error))?;
            ensure!(status["enabled"] == true && status["running"] == false,
                "Disposable LAN configuration must remain without a running listener");
        }
        if options.lan_running_fixture {
            // No NativeHost is constructed in this example. Verify its
            // observable services remain stopped before changing this flag.
            ensure!(cliphost_core::is_headless()
                && host.main_host_state_dto()["verbRpcListenerReady"] == false
                && host.lan_status()["running"] == false,
                "LAN running simulation requires a headless host without native services");
            // Pure AtomicBool + in-process event; never binds TCP/UDP.
            host.lan_set_running(true);
        }
        if options.page == "onboarding" {
            // Exercise all three steps without applying the disposable preferences.
            let output = report.clone();
            Application::new().with_assets(DesignAssets).run(move |cx| {
                let handle = cliphost_gpui::settings::show_onboarding_visual(host, cx);
                handle.update(cx, |_, window, _| {
                    platform::set_geometry(window, None, Some((options.width.into(), options.height.into())))
                }).unwrap().unwrap();
                cx.spawn(async move |cx| {
                    Timer::after(Duration::from_millis(450)).await;
                    #[cfg(windows)]
                    {
                        let hwnd = handle.update(cx, |_, window, _| {
                            platform::hwnd(window).unwrap().0 as isize
                        }).unwrap();
                        capture(hwnd, &output.with_extension("welcome.png")).unwrap();
                    }
                    handle.update(cx, |_, window, cx| {
                        window.dispatch_input(PlatformInput::KeyDown(gpui::KeyDownEvent {
                            keystroke: gpui::Keystroke { key: "right".into(), ..Default::default() },
                            is_held: false,
                        }), cx);
                    }).unwrap();
                    Timer::after(Duration::from_millis(650)).await;
                    let (hwnd, native) = handle.update(cx, |_, window, _| {
                        #[cfg(windows)]
                        let hwnd = platform::hwnd(window).unwrap().0 as isize;
                        #[cfg(not(windows))]
                        let hwnd = 0;
                        (hwnd, native_report(window).unwrap())
                    }).unwrap();
                    let screenshot = capture(hwnd, &output.with_extension("png")).unwrap();
                    handle.update(cx, |_, window, cx| {
                        window.dispatch_input(PlatformInput::KeyDown(gpui::KeyDownEvent {
                            keystroke: gpui::Keystroke { key: "right".into(), ..Default::default() },
                            is_held: false,
                        }), cx);
                    }).unwrap();
                    Timer::after(Duration::from_millis(450)).await;
                    let practice = capture(hwnd, &output.with_extension("practice.png")).unwrap();
                    let result = json!({"page":"onboarding", "native":native, "screenshot":screenshot, "practice":practice});
                    fs::write(output, result.to_string()).unwrap();
                    cx.update(|cx| cx.quit()).ok();
                }).detach();
            });
            #[cfg(windows)]
            {
                let result: Value = serde_json::from_slice(&fs::read(report)?)?;
                ensure!(result["native"]["isForeground"] == false && result["native"]["noActivate"] == true
                    && result["screenshot"]["nonuniform"] == true && result["practice"]["nonuniform"] == true, "Setup fixture must render without activation");
            }
            return Ok(());
        }
        let pairing_code_before_open = options.lan_running_fixture
            .then(|| host.lan_status()["pairingCode"]["code"].as_str().unwrap_or_default().to_owned());
        let pairing_host = host.clone();
        let mut tokens = DesignTokens::from_json(TOKENS_JSON).map_err(|error| anyhow!(error))?;
        if !options.default_size {
            tokens.settings.width = options.width;
            tokens.settings.height = options.height;
        }
        let started = Instant::now();
        let final_report = report.clone();
        let expected_choice = options.choice.clone();
        let expect_scroll_after_open = options.scroll_after_open.is_some();
        let expect_super_menu_scenario = options.super_menu_scenario;
        let expect_fusion_scenario = options.fusion_scenario;
        let clipboard_only = options.clipboard_only;
        let expect_clipboard_scenario = options.clipboard_scenario;
        let image_menu_route = options.page == "clip/image-menu";
        let screenshot = report.with_extension("png");
        let scrolled_screenshot = report.with_extension("scrolled.png");
        Application::new().with_assets(DesignAssets).run(move |cx| {
            let mut handle = None;
            SettingsWindow::show(
                &mut handle,
                host,
                tokens,
                options.dark,
                Some(if image_menu_route { "clip".into() } else { options.page.clone() }),
                cx,
            )
            .expect("create non-activating isolated SettingsWindow");
            let handle = handle.expect("settings window handle");
            if image_menu_route {
                handle.update(cx, |settings, window, cx| {
                    settings.set_route("/main/settings/clip/image-menu", window, cx)
                }).expect("route from the clipboard image menu");
            }
            if !options.default_size {
                // Hidden startup can inherit a work-area-sized client. Establish
                // the requested capture geometry through the own-HWND dispatcher.
                handle
                    .update(cx, |_, window, _| {
                        platform::set_geometry(
                            window,
                            None,
                            Some((f64::from(options.width), f64::from(options.height))),
                        )
                    })
                    .expect("access settings preview")
                    .expect("set preview client size");
            }
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.spawn(async move |cx| {
                let mut scroll_set_at: Option<Instant> = None;
                let mut choice_opened_at: Option<Instant> = None;
                let mut scroll_after_at: Option<Instant> = None;
                let mut geometry_before_scroll: Option<Value> = None;
                let mut geometry_after_scroll: Option<Value> = None;
                let mut screenshot_result: Option<Value> = None;
                let mut scrolled_screenshot_result: Option<Value> = None;
                let mut menu_scenario = SuperMenuScenario::default();
                let mut fusion_step = 0;
                let mut fusion_at = started;
                let mut fusion_error = None;
                let mut clip_step = 0;
                let mut clip_entity = None;
                let mut clip_error = None;
                let mut pairing_code_changed_on_open = false;
                loop {
                    Timer::after(Duration::from_millis(250)).await;
                    let self_exit =
                        started.elapsed() >= Duration::from_millis(options.exit_after_ms);
                    let value = handle.update(cx, |settings, window, cx| {
                        if scroll_set_at.is_none()
                            && settings.settings_choice_visual_diagnostics(cx)["formsReady"] == true
                            && started.elapsed() >= Duration::from_millis(500)
                        {
                            settings.reveal_settings_visual(options.expand.as_deref().or(options.choice.as_deref()), options.query.as_deref(), window, cx);
                            // Old menu routes have a real anchor request. The
                            // default zero probe must not cancel that request.
                            if !options.super_menu_scenario && !options.clipboard_scenario
                                && (matches!(options.page.as_str(), "global" | "clip")
                                    || options.scroll_y > 0.)
                            {
                                settings.set_settings_visual_scroll(options.scroll_y, cx);
                            }
                            scroll_set_at = Some(Instant::now());
                        }
                        // Waiting for a later frame makes this reproduce the
                        // scrolled production trigger instead of its old rect.
                        if choice_opened_at.is_none()
                            && scroll_set_at
                                .is_some_and(|at| at.elapsed() >= Duration::from_millis(500))
                        {
                            if let Some(key) = &options.choice {
                                if settings.open_settings_choice_visual(key, window, cx) {
                                    choice_opened_at = Some(Instant::now());
                                }
                            }
                        }
                        if geometry_before_scroll.is_none()
                            && choice_opened_at
                                .is_some_and(|at| at.elapsed() >= Duration::from_millis(500))
                        {
                            let geometry = settings.settings_choice_visual_diagnostics(cx);
                            if geometry["popup"]["menu"].is_object() {
                                geometry_before_scroll = Some(geometry);
                            }
                        }
                        if scroll_after_at.is_none() && screenshot_result.is_some() {
                            if let Some(scroll_y) = options.scroll_after_open {
                                settings.set_settings_visual_scroll(scroll_y, cx);
                                scroll_after_at = Some(Instant::now());
                            }
                        }
                        if scroll_after_at
                            .is_some_and(|at| at.elapsed() >= Duration::from_millis(500))
                        {
                            geometry_after_scroll =
                                Some(settings.settings_choice_visual_diagnostics(cx));
                        }
                        diagnostics(settings, window, cx, &options, &root, started, self_exit)
                    });
                    let Ok(mut value) = value else {
                        break;
                    };
                    if !pairing_code_changed_on_open {
                        if let Some(before) = &pairing_code_before_open {
                            pairing_code_changed_on_open = pairing_host.lan_status()["pairingCode"]["code"]
                                .as_str().is_some_and(|current| !before.is_empty() && current != before);
                        }
                    }
                    // Retain authority only in memory; reports never disclose
                    // the before/after pairing codes or their expiration data.
                    value["pairingCodeChangedOnOpen"] = json!(pairing_code_changed_on_open);
                    if options.fusion_scenario {
                        if fusion_step < FUSION_STEPS.len() && fusion_error.is_none()
                            && started.elapsed() > Duration::from_secs(2)
                            && fusion_at.elapsed() >= Duration::from_millis(650)
                        {
                            let (expected, _) = FUSION_STEPS[fusion_step];
                            let mode = expected.split_once('#').map(|(_, mode)| mode);
                            let expected = expected.split('#').next().unwrap();
                            let mut step = || -> Result<()> {
                                let anchors = &value["settings"]["captureSections"];
                                if matches!(expected, "shot-capture" | "shot-pin" | "shot-ocr" | "shot-translation" | "shot-save") {
                                    let sections = anchors["sections"].as_array().context("Missing capture sections")?;
                                    ensure!(sections.iter().map(|s| s["id"].as_str()).eq(
                                        ["shot-capture", "shot-pin", "shot-ocr", "shot-translation", "shot-save"].map(Some)
                                    ) && sections.iter().all(|s| s["bounds"].is_object() && s["navBounds"].is_object()), "Missing continuous content: {anchors}");
                                    ensure!(anchors["activeSection"] == expected && anchors["pendingSection"].is_null(),
                                        "expected {expected}, got {anchors}");
                                    let viewport = finite_bounds(&anchors["scrollBounds"])?;
                                    let section = sections.iter().find(|s| s["id"] == expected).context("Missing capture heading")?;
                                    let top = measured_bounds(&section["bounds"])?.1 - viewport.1;
                                    let inset = anchors["anchorInset"].as_f64().unwrap() as f32;
                                    let end = anchors["maximumScrollTop"].as_f64().unwrap() - anchors["scrollTop"].as_f64().unwrap();
                                    ensure!(mode == Some("entry") || (top - inset).abs() < 2.
                                        || (expected == "shot-save" && end.abs() < 2.),
                                        "capture anchor did not settle: {anchors}");
                                } else {
                                    ensure!(value["settings"]["activeCategory"] == expected,
                                        "expected {expected}, got {}", value["settings"]["activeCategory"]);
                                }
                                if matches!(mode, Some("off" | "on")) {
                                    let pages = value["settings"]["sidebarPages"].as_array().context("Missing sidebar")?;
                                    for page in ["shot-gallery", "shot-pins", "shot-capture"] {
                                        ensure!(pages.iter().any(|id| id == page) == (mode == Some("on")),
                                            "capture switch did not update {page}");
                                    }
                                    ensure!(pages.iter().any(|id| id == "trigger"));
                                } else if mode == Some("recent") {
                                    let rules: Value = serde_json::from_slice(&fs::read(root.join("capture/save.json"))?)?;
                                    ensure!(rules["save"]["directory"] == json!(root.join("last-save")),
                                        "Use last folder must update the shared quick save directory");
                                }
                                let png = report.with_extension(format!("{fusion_step}-{expected}.png"));
                                let frame = capture(value["hwnd"].as_i64().unwrap_or_default() as isize, &png)?;
                                ensure!(frame["nonuniform"] == true, "blank {expected} frame");
                                if fusion_step == 0 {
                                    let moved = AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
                                        let before = window.focused(cx);
                                        window.dispatch_input(PlatformInput::KeyDown(gpui::KeyDownEvent {
                                            keystroke: gpui::Keystroke::parse("ctrl-f").unwrap(),
                                            is_held: false,
                                        }), cx);
                                        let after = window.focused(cx);
                                        after.is_some() && after != before
                                    })?;
                                    ensure!(moved, "Ctrl+F must focus search even before clicking a field");
                                }
                                if let Some(&(page, click)) = FUSION_STEPS.get(fusion_step+1) {
                                    let modifier = page.split_once('#').map(|(_, mode)| mode);
                                    if modifier == Some("tab") {
                                        ensure!(dispatch_tab(handle, anchors, page.split('#').next().unwrap(), cx)?);
                                    } else if modifier == Some("right") {
                                        AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
                                            window.dispatch_input(PlatformInput::KeyDown(gpui::KeyDownEvent {
                                                keystroke: gpui::Keystroke::parse("right").unwrap(), is_held: false,
                                            }), cx);
                                        })?;
                                    } else if matches!(modifier, Some("entry" | "customize")) {
                                        // Toolbar customization is the last row above the pin section.
                                        let (x, y, w, h) = finite_bounds(&anchors["scrollBounds"])?;
                                        let pin_y = measured_bounds(&anchors["sections"][1]["bounds"])?.1;
                                        if modifier == Some("entry") {
                                            dispatch_wheel(handle, (x + w / 2., y + h / 2.), (0., y + h / 2. - pin_y), cx)?;
                                        } else {
                                            dispatch_click(handle, (x + w - 80., pin_y - 56.), cx)?;
                                        }
                                    } else if modifier == Some("wheel") {
                                        let (x, y, w, h) = finite_bounds(&anchors["scrollBounds"])?;
                                        dispatch_wheel(handle, (x + w / 2., y + h / 2.), (0., -20_000.), cx)?;
                                    } else if let Some(at) = click {
                                        let button = if modifier == Some("context") { MouseButton::Right } else { MouseButton::Left };
                                        dispatch_pointer(handle, at, button, modifier == Some("extend"), cx)?;
                                    } else {
                                        handle.update(cx, |settings, window, cx| {
                                            settings.set_route(&format!("/main/settings/{page}"),window,cx);
                                        })?;
                                    }
                                }
                                Ok(())
                            };
                            match (step)() {
                                Ok(()) => fusion_step += 1,
                                Err(err) => fusion_error = Some(format!("{err:#}")),
                            }
                            fusion_at = Instant::now();
                        }
                        value["fusionScenario"] = json!({"completedSteps":fusion_step, "error":fusion_error,
                            "passed":fusion_step == FUSION_STEPS.len()});
                    }
                    if options.clipboard_scenario && scroll_set_at.is_some() {
                        if clip_step < CLIPBOARD_STEPS && clip_error.is_none() {
                            match clipboard_step(clip_step, &mut clip_entity, handle, &value, cx) {
                                Ok(true) => clip_step += 1,
                                Ok(false) if self_exit => clip_error = Some(format!(
                                    "Timed out at step {clip_step}, page {}, sections {}",
                                    value["settings"]["clipboardPage"], value["settings"]["clipboardSections"])),
                                Ok(false) => (),
                                Err(error) => clip_error = Some(error.to_string()),
                            }
                        }
                        value["clipboardScenario"] = json!({"completedSteps":clip_step, "expectedSteps":CLIPBOARD_STEPS,
                            "retainedFormEntityId":clip_entity, "error":clip_error, "passed":clip_step == CLIPBOARD_STEPS});
                    }
                    if options.super_menu_scenario {
                        if let Err(error) = menu_scenario.tick(handle, &value, &report, cx) {
                            menu_scenario.error = Some(format!("{error:#}"));
                        }
                        value["superMenuScenario"] = menu_scenario.report();
                    }
                    if screenshot_result.is_none()
                        && (options.query.is_none() || value["settings"]["schemaLoading"] == false)
                        && (!options.lan_running_fixture || pairing_code_changed_on_open)
                        && (geometry_before_scroll.is_some()
                            || (options.choice.is_none()
                                && started.elapsed() >= Duration::from_millis(1500)))
                    {
                        screenshot_result = Some(
                            capture(value["hwnd"].as_i64().unwrap_or(0) as isize, &screenshot)
                                .unwrap_or_else(|error| json!({"error":error.to_string()})),
                        );
                    }
                    if scrolled_screenshot_result.is_none() && geometry_after_scroll.is_some() {
                        scrolled_screenshot_result = Some(
                            capture(
                                value["hwnd"].as_i64().unwrap_or(0) as isize,
                                &scrolled_screenshot,
                            )
                            .unwrap_or_else(|error| json!({"error":error.to_string()})),
                        );
                    }
                    value["choiceOpened"] = json!(choice_opened_at.is_some());
                    value["scrollAfterOpenApplied"] = json!(scroll_after_at.is_some());
                    value["choiceGeometryBeforeScroll"] = json!(geometry_before_scroll);
                    value["choiceGeometryAfterScroll"] = json!(geometry_after_scroll);
                    if let Some(style) = options.tab_style.as_deref() {
                        value["clipListTabMode"] = json!(style);
                    }
                    value["screenshot"] = json!(screenshot_result);
                    value["scrolledScreenshot"] = json!(scrolled_screenshot_result);
                    if let Err(error) = serde_json::to_vec_pretty(&value)
                        .map_err(|error| error.to_string())
                        .and_then(|bytes| {
                            fs::write(&report, bytes).map_err(|error| error.to_string())
                        })
                    {
                        eprintln!("fixture report failed: {error}");
                        cx.update(|cx| cx.quit()).ok();
                        break;
                    }
                    if self_exit {
                        cx.update(|cx| cx.quit()).ok();
                        break;
                    }
                }
            })
            .detach();
        });
        let final_value: Value = serde_json::from_slice(&fs::read(&final_report)?)?;
        if image_menu_route {
            let settings = &final_value["settings"];
            let fields = settings["visibleClipKeys"].as_array().context("Missing clipboard fields")?;
            ensure!(settings["activeCategory"] == "clip" && settings["clipboardPage"] == "image-menu" &&
                fields.iter().all(|field| field.as_str().is_some_and(|key| key.starts_with("ImageMenu"))) &&
                cliphost_core::image_menu::TOOLS.iter().all(|tool|
                    fields.iter().any(|key| key == tool.field) == !(clipboard_only && tool.field == "ImageMenuPin")),
                "Image menu route did not reveal the expected placement controls");
        }
        if expect_fusion_scenario {
            ensure!(final_value["fusionScenario"]["passed"] == true,
                "Fusion scenario failed: {}",final_value["fusionScenario"]);
        }
        if expect_clipboard_scenario {
            ensure!(final_value["clipboardScenario"]["passed"] == true, "Clipboard scenario failed: {}", final_value["clipboardScenario"]);
        }
        if expect_super_menu_scenario && final_value["superMenuScenario"]["passed"] != true {
            bail!(
                "super-menu scenario did not pass all real input and route assertions: {}; see {}",
                final_value["superMenuScenario"],
                final_report.display()
            );
        }
        if let Some(key) = expected_choice {
            if final_value["choiceOpened"] != true
                || !final_value["choiceGeometryBeforeScroll"]["popup"]["menu"].is_object()
            {
                bail!(
                    "dropdown {key} did not open and complete layout; see {}",
                    final_report.display()
                );
            }
            if expect_scroll_after_open
                && !final_value["choiceGeometryAfterScroll"]["popup"]["menu"].is_object()
            {
                bail!(
                    "dropdown {key} did not remain rendered after scrolling; see {}",
                    final_report.display()
                );
            }
        }
        #[cfg(windows)]
        if final_value["native"]["noActivate"] != true
            || final_value["native"]["isForeground"] != false
        {
            bail!(
                "fixture must remain non-activating; see {}",
                final_report.display()
            );
        }
        Ok(())
    }
}
