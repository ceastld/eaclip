//! Debug-only hit-testing and handler routing over real SuperMenuWindow rows.
//! Inputs are dispatched inside this GPUI window, never through global input.
//! Fake registry IDs verify UI branches, not actual OS activation or execution.

use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{anyhow, ensure, Context as _};
use cliphost_core::{
    menu_api::{MenuBuildContext, MenuRegistry},
    AppPaths, HostState,
};
use gpui::{
    point, prelude::*, px, size, AnyWindowHandle, App, Application, Bounds, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Timer, Window, WindowBounds,
    WindowHandle, WindowOptions,
};
use serde_json::{json, Value};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE,
};

use super::{
    column_rect, strip_gear_rect, CascadeSide, Category, Column, Rect, SessionKey, SuperMenuWindow,
};
use crate::{
    platform,
    preview::{DesignTokens, TOKENS_JSON},
    DesignAssets,
};

struct Locations {
    run: PathBuf,
    data: PathBuf,
    report: PathBuf,
}

fn locations(output: &Path) -> anyhow::Result<Locations> {
    ensure!(output.is_absolute(), "--output must be absolute");
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .context("Missing repository root")?
        .canonicalize()?;
    let scratch = repository
        .join(".tmp")
        .canonicalize()
        .context("Create repository .tmp before running this fixture")?;
    ensure!(
        scratch.parent() == Some(repository.as_path())
            && scratch.file_name().is_some_and(|name| name == ".tmp"),
        "Repository .tmp must not escape through a junction"
    );
    let parent = output
        .parent()
        .context("Missing output parent")?
        .canonicalize()?;
    ensure!(
        parent.starts_with(&scratch),
        "--output must be inside repository .tmp"
    );
    let run = parent.join(
        output
            .file_name()
            .context("Missing output directory name")?,
    );
    fs::create_dir(&run).context("--output must be a fresh, nonexistent run directory")?;
    let run = run.canonicalize()?;
    ensure!(
        run.starts_with(&scratch) && run != scratch,
        "Output escaped repository .tmp"
    );
    let data = run.join("data");
    fs::create_dir(&data)?;
    let profile = run.join("profile");
    fs::create_dir(&profile)?;
    let roaming = profile.join("Roaming");
    let local = profile.join("Local");
    fs::create_dir(&roaming)?;
    fs::create_dir(&local)?;
    // Set these before HostState or Application can start a worker. Even the
    // headless recent-file snapshot must stay inside this disposable run.
    std::env::set_var("APPDATA", &roaming);
    std::env::set_var("LOCALAPPDATA", &local);
    std::env::set_var("BETTERCLIP_TAURI_DATA_ROOT", &data);
    let report = run.join("collision-report.json");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&report)?;
    Ok(Locations { run, data, report })
}

#[derive(Clone, Copy)]
struct Scenario {
    name: &'static str,
    width: f32,
    anchor_x: f32,
    depth: usize,
}

const SCENARIOS: [Scenario; 4] = [
    Scenario {
        name: "two-columns-overlap-right",
        width: 440.,
        anchor_x: 12.,
        depth: 2,
    },
    Scenario {
        name: "two-columns-overlap-left",
        width: 440.,
        anchor_x: 148.,
        depth: 2,
    },
    Scenario {
        name: "three-columns-left-then-right",
        width: 600.,
        anchor_x: 308.,
        depth: 3,
    },
    Scenario {
        name: "three-columns-right-then-left",
        width: 600.,
        anchor_x: 12.,
        depth: 3,
    },
];

fn page(index: usize, count: usize) -> Value {
    json!({"status":"Ready","items":(0..count).map(|row| json!({
        "id":format!("collision-{index}-{row}"), "kind":"Command",
        "title":format!("固定菜单 {} · {}", index + 1, row + 1),
        "isEnabled":true, "hasChildren":false, "hasContextMenu":false,
        "invokeMode":"None", "role":"collision-fixture-leaf"
    })).collect::<Vec<_>>()})
}

fn configure(
    menu: &mut SuperMenuWindow,
    window: &mut Window,
    scenario: Scenario,
    cx: &mut gpui::Context<SuperMenuWindow>,
) -> anyhow::Result<Vec<Rect>> {
    let hwnd = platform::hwnd(window).map_err(|error| anyhow!(error))?;
    menu.host.set_super_menu_hwnd(hwnd.0 as isize);
    // Text roots use only this fresh core's settings. An explicit target avoids
    // looking up any external foreground window; query_target sees our HWND.
    menu.host
        .menu_create_session_ex("text", "", hwnd.0 as i64, hwnd.0 as i64);
    menu.retire(cx);
    menu.status.clear();
    menu.state = menu.host.super_menu_state_detail();
    menu.session = SessionKey::from_state(&menu.state);
    // Keep the harmless text registry, but render the generic tree. The text
    // category now owns a dedicated launcher and no longer paints columns.
    menu.category = Category::Window;
    menu.source_hwnd = hwnd.0 as i64;
    menu.state["style"]["menuMaxWidth"] = json!(280.);
    menu.state["style"]["menuFontSize"] = json!(13.);
    menu.state["hostDpiScaleX"] = json!(1.);
    menu.state["hostDpiScaleY"] = json!(1.);
    menu.state["overlayLeftPx"] = json!(0.);
    menu.state["overlayTopPx"] = json!(0.);
    menu.state["overlayWidthPx"] = json!(scenario.width);
    menu.state["overlayHeightPx"] = json!(640.);
    menu.state["anchorScreenX"] = json!(scenario.anchor_x);
    menu.state["anchorScreenY"] = json!(320.);
    let size = (
        f32::from(window.viewport_size().width),
        f32::from(window.viewport_size().height),
    );
    ensure!(
        (size.0 - scenario.width).abs() < 1. && (size.1 - 640.).abs() < 1.,
        "Unexpected client size: {size:?}"
    );
    // Same origin as the real render: below the category strip at its left edge.
    let anchor = menu.menu_anchor(size);
    let mut previous = None;
    let mut side = CascadeSide::Right;
    let mut rects = Vec::new();
    for index in 0..scenario.depth {
        let count = if index == 0 {
            10
        } else if index == 1 && scenario.depth == 3 {
            5
        } else {
            2
        };
        let anchor_y = if index == 1 { 390. } else { 430. };
        let column = Column::from_page(
            format!("fixture-parent-{index}"),
            "children",
            anchor_y,
            &page(index, count),
        );
        let (rect, next_side) = column_rect(
            previous,
            side,
            anchor,
            anchor_y,
            280.,
            count as f32 * 28. + 16.,
            size,
        );
        previous = Some(rect);
        side = next_side;
        rects.push(rect);
        menu.columns.push(column);
    }
    ensure!(
        menu.render_current(&menu.session, menu.value_presentation),
        "Real session guard rejected fixture rows"
    );
    ensure!(
        menu.keyboard_request.is_none() && menu.column_tasks.is_empty(),
        "Fixture unexpectedly scheduled host work"
    );
    cx.notify();
    Ok(rects)
}

fn draw(
    handle: WindowHandle<SuperMenuWindow>,
    cx: &mut impl gpui::AppContext,
) -> anyhow::Result<()> {
    AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear();
    })?;
    Ok(())
}

fn move_and_count(
    handle: WindowHandle<SuperMenuWindow>,
    at: (f32, f32),
    cx: &mut impl gpui::AppContext,
) -> anyhow::Result<usize> {
    AnyWindowHandle::from(handle).update(cx, |root, window, cx| {
        window.dispatch_input(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(at.0), px(at.1)),
                ..Default::default()
            }),
            cx,
        );
        window.refresh();
        window.draw(cx).clear();
        let menu = root
            .downcast::<SuperMenuWindow>()
            .map_err(|_| anyhow!("Fixture root changed"))?;
        Ok(menu.read(cx).columns.len())
    })?
}

// Wait past both the ordinary dwell and the longer diagonal grace period.
const HOVER_SETTLE: Duration = Duration::from_millis(260);

async fn settled_move_count(
    handle: WindowHandle<SuperMenuWindow>,
    at: (f32, f32),
    depth: usize,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<usize> {
    ensure!(move_and_count(handle, at, cx)? == depth, "Hover changed the tree without a dwell");
    Timer::after(HOVER_SETTLE).await;
    Ok(handle.update(cx, |menu, _, _| menu.columns.len())?)
}

#[derive(Clone, Copy, Debug)]
enum RowGesture {
    Hover,
    Left,
    RepeatedLeft,
    Disclosure,
    ContextButton,
    Right,
}

#[derive(Clone, Copy)]
struct RowCase {
    name: &'static str,
    row: usize,
    gesture: RowGesture,
    invokes: bool,
    collection: Option<&'static str>,
}

const ROW_CASES: [RowCase; 20] = [
    RowCase { name: "window-left-invokes", row: 0, gesture: RowGesture::Left, invokes: true, collection: None },
    RowCase { name: "group-left-invokes", row: 1, gesture: RowGesture::Left, invokes: true, collection: None },
    RowCase { name: "window-hover-operations", row: 0, gesture: RowGesture::Hover, invokes: false, collection: Some("children") },
    RowCase { name: "window-disclosure-operations", row: 0, gesture: RowGesture::Disclosure, invokes: false, collection: Some("children") },
    RowCase { name: "window-right-information", row: 0, gesture: RowGesture::Right, invokes: false, collection: Some("context-menu") },
    RowCase { name: "group-hover-children", row: 1, gesture: RowGesture::Hover, invokes: false, collection: Some("children") },
    RowCase { name: "group-disclosure-children", row: 1, gesture: RowGesture::Disclosure, invokes: false, collection: Some("children") },
    RowCase { name: "group-right-context", row: 1, gesture: RowGesture::Right, invokes: false, collection: Some("context-menu") },
    RowCase { name: "embedded-window-root-hover", row: 2, gesture: RowGesture::Hover, invokes: false, collection: Some("children") },
    RowCase { name: "embedded-window-root-left", row: 2, gesture: RowGesture::Left, invokes: false, collection: Some("children") },
    RowCase { name: "copy-more-left-expands-path", row: 3, gesture: RowGesture::Left, invokes: false, collection: Some("children") },
    RowCase { name: "leaf-context-button", row: 4, gesture: RowGesture::ContextButton, invokes: false, collection: Some("context-menu") },
    RowCase { name: "leaf-right-context", row: 4, gesture: RowGesture::Right, invokes: false, collection: Some("context-menu") },
    RowCase { name: "disabled-window-left-ignored", row: 5, gesture: RowGesture::Left, invokes: false, collection: None },
    RowCase { name: "disabled-window-disclosure-ignored", row: 5, gesture: RowGesture::Disclosure, invokes: false, collection: None },
    RowCase { name: "disabled-window-hover-ignored", row: 5, gesture: RowGesture::Hover, invokes: false, collection: None },
    RowCase { name: "disabled-window-right-information", row: 5, gesture: RowGesture::Right, invokes: false, collection: Some("context-menu") },
    RowCase { name: "recent-none-with-payload-path-expands", row: 6, gesture: RowGesture::Left, invokes: false, collection: Some("children") },
    RowCase { name: "opened-none-with-description-path-expands", row: 7, gesture: RowGesture::Left, invokes: false, collection: Some("children") },
    RowCase { name: "window-second-click-count-ignored", row: 0, gesture: RowGesture::RepeatedLeft, invokes: false, collection: None },
];

const FAVORITE_CASES: [RowCase; 4] = [
    RowCase { name: "selection-left-saves", row: 0, gesture: RowGesture::Left, invokes: true, collection: None },
    RowCase { name: "selection-hover-expands", row: 0, gesture: RowGesture::Hover, invokes: false, collection: Some("children") },
    RowCase { name: "selection-disclosure-expands", row: 0, gesture: RowGesture::Disclosure, invokes: false, collection: Some("children") },
    RowCase { name: "selection-right-context", row: 0, gesture: RowGesture::Right, invokes: false, collection: Some("context-menu") },
];

fn interaction_page() -> Value {
    let window = json!({"id":"handler-fixture-window", "title":"Fixture window", "role":"window",
        "kind":"Folder", "hasChildren":true, "hasContextMenu":true, "isEnabled":true,
        "invokeMode":"InvokeAndExpand", "payload":{"windowHandle":42}});
    let mut group = window.clone();
    group["id"] = json!("handler-fixture-group");
    group["title"] = json!("Fixture group");
    group["role"] = json!("window-group");
    let mut root = window.clone();
    root["id"] = json!("handler-fixture-window-root");
    root["title"] = json!("Embedded window root");
    root["invokeMode"] = json!("None");
    root["payload"]["root"] = json!(true);
    let mut disabled = window.clone();
    disabled["id"] = json!("handler-fixture-disabled");
    disabled["title"] = json!("Disabled fixture window");
    disabled["isEnabled"] = json!(false);
    json!({"status":"Ready", "items":[window, group, root,
        {"id":"handler-fixture-copy-more", "title":"Copy more", "role":"file-copy-more",
            "kind":"Folder", "hasChildren":true, "hasContextMenu":false, "isEnabled":true,
            "invokeMode":"Expand", "payload":{"path":"D:\\handler-fixture\\never-open.txt"}},
        {"id":"handler-fixture-leaf", "title":"Leaf with more actions", "role":"handler-fixture-leaf",
            "kind":"Command", "hasChildren":false, "hasContextMenu":true, "isEnabled":true,
            "invokeMode":"Invoke"}, disabled,
        {"id":"handler-fixture-recent-root", "title":"Recent container", "role":"recent",
            "kind":"Folder", "hasChildren":true, "hasContextMenu":false, "isEnabled":true,
            "invokeMode":"None", "payload":{"path":"D:\\handler-fixture\\recent"}},
        {"id":"handler-fixture-opened-root", "title":"Opened container", "role":"opened-folder",
            "kind":"Folder", "hasChildren":true, "hasContextMenu":false, "isEnabled":true,
            "invokeMode":"None", "description":"D:\\handler-fixture\\opened"}]})
}

async fn row_case(
    handle: WindowHandle<SuperMenuWindow>,
    category: Category,
    case: RowCase,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<Value> {
    handle.update(cx, |menu, window, cx| -> anyhow::Result<()> {
        configure(menu, window, Scenario {
            name: "handler-routing", width: 900., anchor_x: 12., depth: 1,
        }, cx)?;
        menu.category = category;
        let page = if category == Category::Favor {
            // Use the actual split-button DTO, but from a separate registry.
            // These IDs cannot reach clipboard capture or external windows.
            let mut context = MenuBuildContext::default();
            context.menu_cfg.show_window_menu_item = false;
            context.menu_cfg.show_book_marks_menu = false;
            context.menu_cfg.show_adder_menu_item = true;
            let mut registry = MenuRegistry::default();
            let root = registry.create_from_context("favor", json!({}), &context)["root"].take();
            ensure!(root["items"][case.row]["role"] == "favor-add", "Missing selection row");
            root
        } else {
            interaction_page()
        };
        menu.columns = vec![Column::from_page(String::new(), "children", 0., &page)];
        cx.notify();
        Ok(())
    })??;
    draw(handle, cx)?;
    // Stable row IDs retain hover state between cases. Leave all rows before
    // dispatching the next gesture, while they still have no pending work.
    move_and_count(handle, (1., 1.), cx)?;
    let at = AnyWindowHandle::from(handle).update(cx, |root, window, cx| {
        let entity = root.downcast::<SuperMenuWindow>()
            .map_err(|_| anyhow!("Fixture root changed"))?;
        let bounds = entity.read(cx).row_bounds.borrow().get(&(0, case.row)).copied()
            .context("Handler fixture row was not painted")?;
        let at = if matches!(case.gesture, RowGesture::Disclosure | RowGesture::ContextButton) {
            point(bounds.right() - px(21.), bounds.center().y)
        } else {
            point(bounds.left() + px(40.), bounds.center().y)
        };
        if matches!(case.gesture, RowGesture::Hover) {
            window.dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
                position: at, ..Default::default()
            }), cx);
            let menu = entity.read(cx);
            ensure!(menu.columns.len() == 1 && !menu.busy && menu.action_task.is_none(),
                "{} bypassed hover dwell", case.name);
        } else {
            let button = if matches!(case.gesture, RowGesture::Right) {
                MouseButton::Right
            } else {
                MouseButton::Left
            };
            let click_count = if matches!(case.gesture, RowGesture::RepeatedLeft) { 2 } else { 1 };
            window.dispatch_input(PlatformInput::MouseDown(MouseDownEvent {
                position: at, button, click_count, ..Default::default()
            }), cx);
            window.dispatch_input(PlatformInput::MouseUp(MouseUpEvent {
                position: at, button, click_count, ..Default::default()
            }), cx);
        }
        Ok::<_, anyhow::Error>(at)
    })??;
    if matches!(case.gesture, RowGesture::Hover) {
        Timer::after(HOVER_SETTLE).await;
    }
    let observation = handle.update(cx, |menu, _, cx| {
        let observation = json!({"name":case.name,"gesture":format!("{:?}", case.gesture),
            "row":case.row,"point":[f32::from(at.x), f32::from(at.y)],
            "busy":menu.busy,"actionPending":menu.action_task.is_some(),
            "columnCount":menu.columns.len(),
            "collection":menu.columns.get(1).map(|column| column.collection),
            "parent":menu.columns.get(1).map(|column| column.parent.clone()),
            "expectedInvokes":case.invokes,"expectedCollection":case.collection,
            "realRegistrySession":menu.session.as_ref().is_some_and(|key| menu.current(key)),
            "sourceHwnd":menu.source_hwnd,
            "scope":"UI handler routing only; fake registry IDs; OS activation not tested"});
        // Explicit clicks are still observed and retired without yielding.
        menu.retire(cx);
        cx.notify();
        observation
    })?;
    let invokes = observation["busy"] == true && observation["actionPending"] == true;
    ensure!(observation["realRegistrySession"] == true, "{} lost its real core session", case.name);
    ensure!(invokes == case.invokes, "{} invoked={invokes}, expected {}: {observation}", case.name, case.invokes);
    ensure!(observation["collection"].as_str() == case.collection,
        "{} opened an unexpected collection: {observation}", case.name);
    ensure!(case.collection.is_none_or(|_| observation["columnCount"] == 2),
        "{} failed to create exactly one child column: {observation}", case.name);
    if !case.invokes {
        ensure!(observation["actionPending"] == false && observation["busy"] == false,
            "{} accidentally scheduled a command: {observation}", case.name);
    }
    Ok(observation)
}

/// Use real, locally registered groups so both pages resolve through load_column.
/// No item is invoked. The hidden window needs explicit draws for animation frames.
async fn hover_switch_case(
    handle: WindowHandle<SuperMenuWindow>,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<Value> {
    const HINT_SETTLE: Duration = Duration::from_millis(1100);
    handle.update(cx, |menu, window, cx| -> anyhow::Result<()> {
        for group in ["First", "Second"] {
            menu.host.text_action_upsert(&json!({
                "title":format!("{group} child"), "group":group, "type":"SingleReplace"
            })).map_err(|error| anyhow!(error))?;
        }
        configure(menu, window, Scenario {
            name: "hover-switch", width: 900., anchor_x: 410., depth: 1,
        }, cx)?;
        menu.category = Category::Favor;
        // Leave room for a left-hand hint and two menu columns on the right.
        menu.state["style"]["showMenuLocation"] = json!(0);
        menu.state["style"]["menuMaxWidth"] = json!(220.);
        let mut root = Column::from_page(String::new(), "children", 0., &menu.state["root"]);
        ensure!(root.items.len() == 2 && root.items[0]["title"] == "First"
            && root.items[1]["title"] == "Second", "Expected two local fixture groups");
        root.items[0]["description"] = json!("/local/full/path/fixture");
        root.items[1]["description"] = json!("Second");
        menu.columns = vec![root];
        Ok(())
    })??;
    draw(handle, cx)?;
    move_and_count(handle, (1., 1.), cx)?;
    let [first, second] = handle.update(cx, |menu, _, _| {
        [0, 1].map(|row| {
            let center = menu.row_bounds.borrow()[&(0, row)].center();
            (f32::from(center.x), f32::from(center.y))
        })
    })?;
    // A sweep across both rows and out of the card must not leave a late popup.
    for at in [first, second, (1., 1.)] {
        ensure!(move_and_count(handle, at, cx)? == 1, "Fast sweep opened a child");
    }
    Timer::after(HOVER_SETTLE).await;
    ensure!(handle.update(cx, |menu, _, _| menu.columns.len() == 1 && menu.column_tasks.is_empty())?,
        "A stale hover opened a child after leaving the card");

    move_and_count(handle, first, cx)?;
    Timer::after(HOVER_SETTLE).await;
    draw(handle, cx)?;
    let (popup, entry, start_y, inside) = handle.update(cx, |menu, _, _| -> anyhow::Result<_> {
        let child = menu.columns.get(1).context("First group did not expand")?;
        ensure!(child.items.first().is_some_and(|item| item["title"] == "First child"),
            "First group did not load its registered child");
        ensure!(menu.hint_rect.get().is_none(), "Hint appeared as soon as the submenu opened");
        let center = menu.row_bounds.borrow()[&(1, 0)].center();
        Ok((child.popup, child.entry, menu.column_rects.borrow()[&1].y,
            (f32::from(center.x), f32::from(center.y))))
    })??;
    Timer::after(HINT_SETTLE).await;
    draw(handle, cx)?;
    let hint = handle.update(cx, |menu, _, _| -> anyhow::Result<_> {
        let hint = menu.hint_rect.get().context("No hint after resting on the path")?;
        let columns = menu.column_rects.borrow();
        ensure!(hint.width > 0. && hint.height > 0. && hint.x >= 0. && hint.y >= 0.
            && hint.y + hint.height <= 640. && columns.len() == 2
            && columns.values().all(|column| hint.x + hint.width <= column.x),
            "Hint was not clear of the entire cascade on its left: {hint:?}, {columns:?}");
        Ok(json!({"bounds":[hint.x,hint.y,hint.width,hint.height],
            "columnLefts":[columns[&0].x,columns[&1].x]}))
    })??;
    AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
        window.dispatch_input(PlatformInput::ScrollWheel(gpui::ScrollWheelEvent {
            position: point(px(first.0), px(first.1)),
            delta: gpui::ScrollDelta::Lines(point(0., 1.)),
            ..Default::default()
        }), cx);
    })?;
    draw(handle, cx)?;
    ensure!(handle.update(cx, |menu, _, _| menu.hint_rect.get().is_none())?,
        "Wheel input left a stale hint visible");
    move_and_count(handle, (1., 1.), cx)?;
    move_and_count(handle, first, cx)?;
    Timer::after(HINT_SETTLE).await;
    draw(handle, cx)?;
    ensure!(handle.update(cx, |menu, _, _| menu.hint_rect.get().is_some())?,
        "Resting on the same row after re-entry did not show its hint");
    // Crossing a sibling on the way into the child must not replace it.
    move_and_count(handle, second, cx)?;
    ensure!(handle.update(cx, |menu, _, _| menu.hint_rect.get().is_none())?,
        "Changing rows left the previous hint visible");
    move_and_count(handle, inside, cx)?;
    Timer::after(HOVER_SETTLE).await;
    ensure!(handle.update(cx, |menu, _, _| menu.columns.get(1).is_some_and(|col| col.entry == entry))?,
        "Entering the open child failed to cancel the sibling hover");

    ensure!(move_and_count(handle, second, cx)? == 2, "Switch removed the visible popup");
    let mut samples = vec![start_y];
    for _ in 0..80 {
        Timer::after(Duration::from_millis(16)).await;
        draw(handle, cx)?;
        let arrived = handle.update(cx, |menu, _, _| -> anyhow::Result<bool> {
            let child = menu.columns.get(1).context("Popup disappeared during the switch")?;
            ensure!(child.popup == popup && !child.items.is_empty(),
                "Popup was rebuilt or emptied during the switch");
            let y = menu.column_rects.borrow().get(&1).context("Popup was not painted")?.y;
            ensure!(samples.last().is_none_or(|last| y >= *last), "Popup jumped backwards");
            samples.push(y);
            Ok(child.items[0]["title"] == "Second child" && y == child.anchor_y)
        })??;
        if arrived { break; }
    }
    Timer::after(HINT_SETTLE).await;
    draw(handle, cx)?;
    handle.update(cx, |menu, _, cx| {
        ensure!(menu.hint_rect.get().is_none(), "A repeated short title produced a redundant hint");
        let child = menu.columns.get(1).context("Second group did not expand")?;
        let end_y = menu.column_rects.borrow()[&1].y;
        ensure!(child.popup == popup && child.entry != entry
            && menu.columns[0].items[1]["id"] == child.parent
            && child.items.first().is_some_and(|item| item["title"] == "Second child"),
            "Switch did not replace the page in the same popup");
        ensure!(end_y > start_y && (end_y - child.anchor_y).abs() < 1.,
            "Popup missed its second row: {start_y} -> {end_y}, expected {}", child.anchor_y);
        ensure!(!menu.busy && menu.action_task.is_none(), "Hover dispatched a command");
        let result = json!({"name":"hover-sweep-cancel-and-switch","passed":true,
            "popup":popup,"firstEntry":entry,"secondEntry":child.entry,
            "fromY":start_y,"toY":end_y,"sampledY":samples,"delayedHint":hint});
        menu.retire(cx);
        cx.notify();
        Ok(result)
    })?
}

/// Exercise the window-row hover path without enumerating or activating desktop
/// windows. Two registered text groups supply comparable local 11-row pages.
/// Times cover in-process input and manual GPUI draws, not native presentation.
async fn window_switch_case(
    handle: WindowHandle<SuperMenuWindow>,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<Value> {
    const ROWS: usize = 40;
    const COMMANDS: [&str; 11] = [
        "置顶", "鼠标穿透", "窗口状态", "最小化", "最大化", "居中",
        "窗口操作", "关闭窗口", "结束进程", "显示", "不透明度",
    ];
    handle.update(cx, |menu, window, cx| -> anyhow::Result<()> {
        let groups = ["Window A", "Window B"];
        for group in groups {
            for command in COMMANDS {
                menu.host.text_action_upsert(&json!({
                    "group":group, "title":command, "type":"SingleReplace",
                })).map_err(|error| anyhow!(error))?;
            }
        }
        configure(menu, window, Scenario {
            name: "window-hover-latency", width: 900., anchor_x: 12., depth: 1,
        }, cx)?;
        menu.state["anchorScreenY"] = json!(130.);
        menu.state["style"]["showMenuLocation"] = json!(0);
        let mut root = Column::from_page(String::new(), "children", 0., &menu.state["root"]);
        let ids: Vec<_> = groups.iter().map(|name| {
            root.items.iter().find(|item| item["title"] == *name)
                .map(|item| item["id"].clone()).context("Missing registered command group")
        }).collect::<anyhow::Result<_>>()?;
        root.items = (0..ROWS).map(|row| {
            let id = ids.get(row).cloned().unwrap_or_else(|| json!(format!("window-only-{row}")));
            let title = format!("年度项目交付与验收资料汇总表 · 第 {row:02} 版 — 示例编辑器");
            json!({"id":id,"kind":"Folder","role":"window","title":title,"description":title,
                "icon":"fa:Light_Code","invokeMode":"InvokeAndExpand","isEnabled":true,
                "hasChildren":true,"hasContextMenu":true,"payload":{"windowHandle":4208+row},
                "visual":{"window":{"title":title,"app":"示例编辑器","exe":"Fixture.exe",
                    "pid":4208+row,"foreground":row==0,"topmost":row%7==1,"minimized":row%4==3,
                    "maximized":false,"opacity":100,"penetrate":false}}})
        }).collect();
        menu.columns = vec![root];
        Ok(())
    })??;
    draw(handle, cx)?;
    Timer::after(HOVER_SETTLE).await;
    move_and_count(handle, (1., 1.), cx)?;
    let targets = handle.update(cx, |menu, _, _| [0, 1].map(|row| {
        let center = menu.row_bounds.borrow()[&(0, row)].center();
        ((f32::from(center.x), f32::from(center.y)), menu.columns[0].items[row]["id"].clone())
    }))?;
    let mut popup = None;
    let mut previous_entry = None;
    let mut measurements = Vec::new();
    let ms = |duration: Duration| duration.as_secs_f64() * 1000.;
    for row in [0, 1, 0, 1, 0, 1] {
        let (at, target) = &targets[row];
        let start = std::time::Instant::now();
        move_and_count(handle, *at, cx)?;
        let move_and_draw_ms = ms(start.elapsed());
        let mut ready_ms = None;
        let mut frames = Vec::new();
        loop {
            Timer::after(Duration::from_millis(8)).await;
            let draw_start = std::time::Instant::now();
            draw(handle, cx)?;
            let draw_ms = ms(draw_start.elapsed());
            let elapsed = ms(start.elapsed());
            let frame = handle.update(cx, |menu, _, _| -> anyhow::Result<_> {
                ensure!(!menu.busy && menu.action_task.is_none(), "Window hover ran a command");
                let Some(child) = menu.columns.get(1) else { return Ok(None) };
                ensure!(child.status != "Error", "Window hover failed: {}", child.message);
                let rect = menu.column_rects.borrow().get(&1).copied();
                if popup.is_some() {
                    ensure!(popup == Some(child.popup) && child.items.len() == COMMANDS.len(),
                        "Window switch replaced or emptied its popup");
                }
                let ready = !child.loading && child.parent == *target
                    && child.items.len() == COMMANDS.len();
                Ok(rect.map(|r| (child.popup, child.entry, r.y, child.anchor_y, ready)))
            })??;
            ensure!(popup.is_none() || frame.is_some(), "Visible window popup disappeared");
            frames.push(json!({"atMs":elapsed,"drawMs":draw_ms,"y":frame.map(|f| f.2)}));
            if let Some((visible, entry, y, anchor, true)) = frame {
                ready_ms.get_or_insert(elapsed);
                ensure!(Some(entry) != previous_entry, "Window switch retained stale input handlers");
                if (y - anchor).abs() < 0.01 {
                    measurements.push(json!({"row":row,"popup":visible,"entry":entry,
                        "moveAndDrawMs":move_and_draw_ms,"readyMs":ready_ms,"settledMs":elapsed,
                        "anchorY":anchor,"frames":frames}));
                    popup = Some(visible);
                    previous_entry = Some(entry);
                    break;
                }
            }
            // A missing result must not hang the fixture. Latencies are only reported.
            ensure!(frames.len() < 240, "Window hover never settled on row {row}");
        }
    }
    // Offscreen rows should still occupy their original scroll slots. Restore
    // the first row and confirm that it opens its own commands, not a stale page.
    move_and_count(handle, (1., 1.), cx)?;
    let scroll = handle.update(cx, |menu, _, cx| {
        crate::smooth_wheel::scroll_handle(("super-column", menu.columns[0].entry), cx)
    })?;
    ensure!(scroll.max_offset().height > px(0.), "Expected a scrollable window list");
    scroll.set_offset(point(px(0.), -scroll.max_offset().height));
    draw(handle, cx)?;
    handle.update(cx, |menu, _, _| -> anyhow::Result<()> {
        let rows = menu.row_bounds.borrow();
        let last = rows.get(&(0, ROWS - 1)).context("Last window did not render after scrolling")?;
        ensure!(last.size.height > px(0.) && last.bottom() <= px(640.), "Last window is clipped");
        ensure!(!rows.contains_key(&(0, 0)), "First window retained stale bounds after scrolling");
        Ok(())
    })??;
    scroll.set_offset(point(px(0.), px(0.)));
    draw(handle, cx)?;
    move_and_count(handle, targets[0].0, cx)?;
    Timer::after(HOVER_SETTLE).await;
    draw(handle, cx)?;
    handle.update(cx, |menu, _, cx| -> anyhow::Result<()> {
        ensure!(menu.columns.get(1).is_some_and(|col| col.parent == targets[0].1
            && col.items.len() == COMMANDS.len() && Some(col.popup) == popup),
            "Scrolling back failed to restore the correct window commands");
        menu.retire(cx);
        cx.notify();
        Ok(())
    })??;
    Ok(json!({"name":"window-hover-latency","passed":true,"windowRows":ROWS,
        "scrollRoundTrip":true,
        "scope":"Synthetic window rows, local text-group pages, manual GPUI draws",
        "commandsPerPage":COMMANDS.len(),"measurements":measurements}))
}

fn start_setting_click(
    handle: WindowHandle<SuperMenuWindow>,
    control: bool,
    cx: &mut impl gpui::AppContext,
) -> anyhow::Result<()> {
    handle.update(cx, |menu, window, cx| -> anyhow::Result<()> {
        configure(menu, window, Scenario {
            name: "successful-setting-click", width: 900., anchor_x: 12., depth: 1,
        }, cx)?;
        let mut node = menu.state["root"]["items"].as_array()
            .and_then(|items| items.iter().find(|node| node["role"] == "setting"))
            .cloned().context("Fresh text registry has no settings command")?;
        // This case tests successful command replies and Ctrl ownership. The
        // production tree now deliberately strips its old trailing settings
        // row, so give this harmless registry-backed command a fixture role.
        node["role"] = json!("fixture-successful-command");
        menu.columns = vec![Column::from_page(String::new(), "children", 0.,
            &json!({"status":"Ready", "items":[node]}))];
        menu.status.clear();
        menu.host.take_pending_nav("main");
        cx.notify();
        Ok(())
    })??;
    draw(handle, cx)?;
    move_and_count(handle, (1., 1.), cx)?;
    AnyWindowHandle::from(handle).update(cx, |root, window, cx| -> anyhow::Result<()> {
        let entity = root.downcast::<SuperMenuWindow>()
            .map_err(|_| anyhow!("Fixture root changed"))?;
        let bounds = entity.read(cx).row_bounds.borrow().get(&(0, 0)).copied()
            .context("Settings fixture row was not painted")?;
        let at = point(bounds.left() + px(40.), bounds.center().y);
        let modifiers = gpui::Modifiers { control, ..Default::default() };
        window.dispatch_input(PlatformInput::MouseDown(MouseDownEvent {
            position: at, button: MouseButton::Left, click_count: 1, modifiers,
            ..Default::default()
        }), cx);
        window.dispatch_input(PlatformInput::MouseUp(MouseUpEvent {
            position: at, button: MouseButton::Left, click_count: 1, modifiers,
            ..Default::default()
        }), cx);
        ensure!(entity.read(cx).action_task.is_some(), "Settings click did not reach invoke");
        Ok(())
    })??;
    Ok(())
}

fn finish_setting_click(
    handle: WindowHandle<SuperMenuWindow>,
    control: bool,
    cx: &mut impl gpui::AppContext,
) -> anyhow::Result<Value> {
    let observation = handle.update(cx, |menu, _, cx| {
        let observation = json!({"name":if control { "ctrl-click-keeps-menu-after-success" } else { "plain-click-closes-menu-after-success" },
            "control":control,"actionPending":menu.action_task.is_some(),"busy":menu.busy,
            "sessionCurrent":menu.session.as_ref().is_some_and(|key| menu.current(key)),
            "hostVisible":menu.host.super_menu_state_detail()["visible"],
            "status":menu.status,"mainRoute":menu.host.take_pending_nav("main"),
            "scope":"Real headless settings command and GPUI reply; no displayed settings window or OS activation"});
        menu.retire(cx);
        cx.notify();
        observation
    })?;
    ensure!(observation["actionPending"] == false && observation["busy"] == false,
        "Settings handler failed to complete: {observation}");
    ensure!(observation["mainRoute"] == "/main/settings/textAction" && observation["status"] == "",
        "Settings command did not complete successfully: {observation}");
    ensure!(observation["sessionCurrent"] == control && observation["hostVisible"] == control,
        "Successful click did not preserve the expected menu visibility: {observation}");
    Ok(observation)
}

fn dispatch_left_click(
    handle: WindowHandle<SuperMenuWindow>,
    at: gpui::Point<gpui::Pixels>,
    cx: &mut impl gpui::AppContext,
) -> anyhow::Result<()> {
    AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
        window.dispatch_input(PlatformInput::MouseDown(MouseDownEvent {
            position: at, button: MouseButton::Left, click_count: 1, ..Default::default()
        }), cx);
        window.dispatch_input(PlatformInput::MouseUp(MouseUpEvent {
            position: at, button: MouseButton::Left, click_count: 1, ..Default::default()
        }), cx);
    })?;
    Ok(())
}

fn open_menu_settings(
    handle: WindowHandle<SuperMenuWindow>,
    cx: &mut impl gpui::AppContext,
) -> anyhow::Result<()> {
    let at = handle.update(cx, |menu, window, cx| -> anyhow::Result<_> {
        configure(menu, window, Scenario {
            name: "in-menu-settings", width: 900., anchor_x: 12., depth: 1,
        }, cx)?;
        // Collision cases force a 280 DIP column. Settings start with the
        // persisted dimensions, as they do when opening a real menu.
        menu.state["style"] = menu.host.super_menu_style();
        menu.settings_control_bounds.borrow_mut().clear();
        let size = (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height));
        let gear = strip_gear_rect(menu.strip_rect(size));
        Ok(point(px(gear.x + gear.width / 2.), px(gear.y + gear.height / 2.)))
    })??;
    draw(handle, cx)?;
    dispatch_left_click(handle, at, cx)?;
    ensure!(handle.update(cx, |menu, _, _| menu.settings_open && !menu.settings_general)?,
        "Actual settings gear click did not open the window-category panel");
    Ok(())
}

fn click_grouping_setting(
    handle: WindowHandle<SuperMenuWindow>,
    cx: &mut impl gpui::AppContext,
) -> anyhow::Result<Value> {
    draw(handle, cx)?;
    let (at, before) = handle.update(cx, |menu, _, _| -> anyhow::Result<_> {
        let key = menu.session.as_ref().context("No settings menu session")?;
        let index = super::WINDOW_SETTINGS.iter().position(|spec| spec.key == "Grouping")
            .context("Missing grouping switch")?;
        let rect = menu.settings_control_bounds.borrow().get(&index).copied()
            .context("Grouping switch was not painted")?;
        let value = menu.settings_values.get(&("menu_global", "Grouping".to_string()))
            .and_then(Value::as_bool).context("Missing live grouping setting")?;
        Ok((rect.center(), json!({"sessionId":key.id,"generation":key.generation,"expected":!value})))
    })??;
    dispatch_left_click(handle, at, cx)?;
    ensure!(handle.update(cx, |menu, _, _| menu.busy && menu.category_task.is_some())?,
        "Actual switch click did not schedule the menu rebuild");
    Ok(before)
}

fn check_live_dimensions(
    handle: WindowHandle<SuperMenuWindow>, config_path: &Path, cx: &mut impl gpui::AppContext,
) -> anyhow::Result<Value> {
    draw(handle, cx)?;
    let (session, entry, initial_height) = handle.update(cx, |menu, _, cx| {
        menu.columns.push(Column::from_page("collision-0-0".into(), "children", 280., &page(1, 2)));
        cx.notify();
        (menu.session.clone(), menu.columns[1].entry, menu.row_bounds.borrow()[&(0, 0)].size.height)
    })?;
    for (key, style, start, step, clicks) in [
        ("MenuFontSize", "menuFontSize", 12, 1, 7),
        ("MenuMaxWidth", "menuMaxWidth", 300, 10, 4),
    ] {
        let index = super::GENERAL_SETTINGS.iter().position(|spec| spec.key == key).unwrap();
        let rect = handle.update(cx, |menu, _, _| menu.settings_control_bounds.borrow()[&index])?;
        // Reuse the original coordinates, as for repeated clicks without moving the mouse.
        for i in 1..=clicks + 1 {
            let decrease = i > clicks;
            let x = if decrease { rect.left() + px(13.) } else { rect.right() - px(13.) };
            dispatch_left_click(handle, point(x, rect.center().y), cx)?;
            // Also exercise two presses delivered within a single frame.
            if i != 2 { draw(handle, cx)?; }
            let expected = f64::from(start + step * if decrease { clicks - 1 } else { i });
            handle.update(cx, |menu, _, _| -> anyhow::Result<()> {
                ensure!(menu.settings_open && menu.settings_general && !menu.busy
                    && menu.category_task.is_none() && menu.session == session
                    && menu.columns.get(1).is_some_and(|col| col.entry == entry),
                    "{key} click {i} dismissed the editor or recreated the menu");
                let actual = menu.settings_control_bounds.borrow()[&index];
                ensure!(actual == rect, "{key} control moved from {rect:?} to {actual:?}");
                ensure!(menu.setting_value(&super::GENERAL_SETTINGS[index]).as_f64() == Some(expected)
                    && menu.state["style"][style].as_f64() == Some(expected), "{key} click {i} lost its preview");
                Ok(())
            })??;
        }
    }
    let saved: Value = serde_json::from_slice(&fs::read(config_path)?)?;
    ensure!(saved["MenuFontSize"].as_f64() == Some(18.) && saved["MenuMaxWidth"].as_f64() == Some(330.),
        "Menu dimensions were not saved");
    handle.update(cx, |menu, _, _| {
        let height = menu.row_bounds.borrow()[&(0, 0)].size.height;
        let width = menu.column_rects.borrow()[&0].width;
        ensure!(height > initial_height && width == 330., "Painted menu dimensions did not change");
        Ok(json!({"name":"in-menu-live-dimensions","passed":true,"fontSize":18,"width":width,
            "heightBefore":f32::from(initial_height),"heightAfter":f32::from(height)}))
    })?
}

fn finish_grouping_setting(
    handle: WindowHandle<SuperMenuWindow>,
    before: &Value,
    config_path: &Path,
    cx: &mut impl gpui::AppContext,
) -> anyhow::Result<Value> {
    let persisted: Value = serde_json::from_slice(&fs::read(config_path)?)?;
    let observation = handle.update(cx, |menu, _, _| {
        let key = menu.session.as_ref();
        json!({"name":"in-menu-switch-persists-and-rebuilds",
            "expected":before["expected"],"persisted":persisted["Grouping"],
            "windowThumbnail":menu.state["style"]["windowThumbnail"],
            "displayedValue":menu.settings_values.get(&("menu_global", "Grouping".to_string())),
            "sessionChanged":key.is_some_and(|key| key.id != before["sessionId"].as_str().unwrap_or("")
                || Some(i64::from(key.generation)) != before["generation"].as_i64()),
            "sessionCurrent":key.is_some_and(|key| menu.current(key)),
            "settingsOpen":menu.settings_open,"generalTab":menu.settings_general,
            "category":menu.category.action(),"busy":menu.busy,"status":menu.status,
            "scope":"Actual hidden GPUI gear/switch events, settings form, disk JSON and rebuilt core session; no global input or window capture"})
    })?;
    ensure!(observation["persisted"] == before["expected"]
        && observation["windowThumbnail"] == false
        && observation["displayedValue"] == before["expected"],
        "Grouping did not persist or previews were enabled: {observation}");
    ensure!(observation["sessionChanged"] == true && observation["sessionCurrent"] == true
        && observation["settingsOpen"] == true && observation["generalTab"] == false
        && observation["category"] == "window" && observation["busy"] == false
        && observation["status"] == "", "Menu rebuild lost its settings state: {observation}");
    handle.update(cx, |menu, _, cx| { menu.retire(cx); cx.notify(); })?;
    Ok(observation)
}

/// Click inside the real flyout. Recompute its origin after each click since
/// switching from five icons to four labelled tabs can move the panel.
fn click_category_control(
    handle: WindowHandle<SuperMenuWindow>, offset: (f32, f32), cx: &mut impl gpui::AppContext,
) -> anyhow::Result<()> {
    draw(handle, cx)?;
    let at = handle.update(cx, |menu, window, _| {
        let size = (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height));
        let span = menu.settings_span(menu.strip_rect(size));
        let (x, y) = super::settings_panel_origin(span, size, super::SETTINGS_PANEL_WIDTH);
        point(px(x + offset.0), px(y + offset.1))
    })?;
    dispatch_left_click(handle, at, cx)
}

fn clip_delete_acceptance_case(
    handle: WindowHandle<SuperMenuWindow>,
    cx: &mut impl gpui::AppContext,
) -> anyhow::Result<Value> {
    let observation = handle.update(cx, |menu, window, cx| -> anyhow::Result<Value> {
        configure(menu, window, Scenario {
            name: "clip-delete-acceptance", width: 900., anchor_x: 12., depth: 1,
        }, cx)?;
        menu.category = Category::Clipboard;
        menu.clips = vec![json!({"id":"handler-fixture-never-delete", "kind":"TextClipItem",
            "displayText":"Synthetic row; never stored in the database"})];
        menu.selected = 0;
        menu.clips_total = 2;
        menu.clips_next_skip = 1;
        menu.clips_more = true;
        menu.clips_more_task = Some(gpui::Task::ready(()));
        menu.clip_action("delete", cx);
        let retired_on_accept = menu.clips_more_task.is_none();
        let accepted = menu.busy && menu.action_task.is_some();
        menu.load_more_clips(cx);
        let observation = json!({"name":"clip-delete-retires-page-before-mutation",
            "realRegistrySession":menu.session.as_ref().is_some_and(|key| menu.current(key)),
            "sourceHwnd":menu.source_hwnd,"deleteAccepted":accepted,
            "pageRetiredOnAccept":retired_on_accept,
            "pageStayedRetiredWhileBusy":menu.clips_more_task.is_none(),
            "actionStillPending":menu.action_task.is_some(),"busy":menu.busy,
            "nextSkip":menu.clips_next_skip,"loadedRows":menu.clips.len(),
            "scope":"Real clip_action acceptance and busy guard only; retire in the same UI turn before polling the delete task; no database deletion result"});
        // This foreground task has not had an event-loop turn to run. Drop it
        // here so the fixture never reaches a database mutation or its reply.
        menu.retire(cx);
        cx.notify();
        Ok(observation)
    })??;
    ensure!(observation["realRegistrySession"] == true && observation["deleteAccepted"] == true,
        "Synthetic delete did not reach the accepted action path: {observation}");
    ensure!(observation["pageRetiredOnAccept"] == true && observation["pageStayedRetiredWhileBusy"] == true
        && observation["actionStillPending"] == true && observation["busy"] == true,
        "Delete acceptance left or restarted pagination: {observation}");
    ensure!(observation["nextSkip"] == 1 && observation["loadedRows"] == 1,
        "Delete acceptance ran the result handler prematurely: {observation}");
    Ok(observation)
}

fn foreground() -> usize {
    unsafe { GetForegroundWindow().0 as usize }
}

fn isolation(
    host: &HostState,
    handle: WindowHandle<SuperMenuWindow>,
    before: usize,
    cx: &App,
) -> anyhow::Result<Value> {
    handle.read_with(cx, |menu, _| {
        ensure!(
            menu.column_tasks.is_empty()
                && menu.action_task.is_none()
                && menu.keyboard_request.is_none()
                && menu.native_key_request.is_none(),
            "Unexpected host tasks"
        );
        Ok(())
    })??;
    let actual = host.lan_status();
    ensure!(
        cliphost_core::is_headless()
            && actual["enabled"] == false
            && actual["running"] == false
            && host.lan_listener_port().is_none(),
        "Core isolation invariant failed"
    );
    ensure!(foreground() == before, "Foreground HWND changed");
    Ok(
        json!({"headless":true,"lanStarted":false,"apiStarted":false,"rpcStarted":false,
        "nativeHostStarted":false,"captureStarted":false,"hooksStarted":false,"trayStarted":false,
        "foregroundBefore":before,"foregroundAfter":foreground(),"foregroundPreserved":true}),
    )
}

fn write_report(path: &Path, report: &Value) -> anyhow::Result<()> {
    fs::write(path, serde_json::to_vec_pretty(report)?)?;
    Ok(())
}

pub fn run(arguments: impl IntoIterator<Item = String>) -> anyhow::Result<()> {
    let mut args = arguments.into_iter();
    let first = args
        .next()
        .context("Usage: super_menu_collision --output <fresh-absolute-repo-.tmp-directory>")?;
    if matches!(first.as_str(), "--help" | "-h") {
        println!("Usage: super_menu_collision --output <fresh-absolute-repo-.tmp-directory>\nIn-process GPUI hover/click handler routing; no physical/global input or actual OS activation.");
        return Ok(());
    }
    ensure!(first == "--output", "Expected --output");
    let locations = locations(&PathBuf::from(
        args.next().context("--output requires a directory")?,
    ))?;
    ensure!(args.next().is_none(), "Unexpected extra argument");
    let initial = json!({"mode":"super-menu-collision-fixture","passed":false,"complete":false,
        "pid":std::process::id(),"windowHidden":true,"physicalMouseVerified":false,
        "osActivationVerified":false,"uiHandlerRoutingVerified":false,
        "input":"in-process GPUI MouseMove/MouseDown/MouseUp; fake registry IDs; no physical/global input",
        "runRoot":locations.run,"dataRoot":locations.data,"cases":[],"interactionCases":[],
        "acceptanceCases":[],"successfulReplyCases":[],"settingsCases":[]});
    write_report(&locations.report, &initial)?;
    cliphost_core::force_headless(true);
    let settings_file = locations.data.join("Configs/GlobalMenuConfig.json");
    let setup = (|| -> anyhow::Result<_> {
        let host = Arc::new(
            HostState::open(AppPaths::from_data_root(locations.data), 29065)
                .map_err(|error| anyhow!(error))?,
        );
        // The category check hides four tabs. Fusion hides Clipboard by default.
        host.settings_form_update(&json!({"configId":"menu_global","values":{
            "VisibleCategories":cliphost_core::extra_settings::MENU_CATEGORIES.join(",")
        }})).map_err(|error| anyhow!(error))?;
        let tokens = DesignTokens::from_json(TOKENS_JSON).map_err(|error| anyhow!(error))?;
        Ok((host, tokens))
    })();
    let (host, tokens) = match setup {
        Ok(value) => value,
        Err(error) => {
            let mut report = initial;
            report["complete"] = json!(true);
            report["error"] = json!(format!("{error:#}"));
            write_report(&locations.report, &report)?;
            return Err(error);
        }
    };
    let before = foreground();
    let result = Arc::new(Mutex::new(initial));
    let completed = result.clone();
    let report_path = locations.report.clone();
    Application::new().with_assets(DesignAssets).run(move |cx| {
        let configured = (|| -> anyhow::Result<WindowHandle<SuperMenuWindow>> {
            let bounds = Bounds::centered(None, size(px(440.), px(640.)), cx);
            let view_host = host.clone();
            let handle = cx.open_window(WindowOptions {
                titlebar: None, focus: false, show: false, is_resizable: false, is_minimizable: false,
                window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default()
            }, move |_, cx| cx.new(|cx| SuperMenuWindow::new(view_host, tokens, true, cx)))?;
            handle.update(cx, |_, window, _| -> anyhow::Result<()> {
                platform::set_no_activate(window, true).map_err(|error| anyhow!(error))?;
                platform::set_geometry(window, None, Some((440., 640.))).map_err(|error| anyhow!(error))?;
                // Keep the native HWND hidden. Manual draw still produces real
                // hitboxes, without intercepting the user's physical pointer.
                Ok(())
            })??;
            Ok(handle)
        })();
        let handle = match configured {
            Ok(handle) => handle,
            Err(error) => {
                let mut report = result.lock().unwrap();
                report["error"] = json!(format!("{error:#}"));
                report["complete"] = json!(true);
                let _ = write_report(&report_path, &report);
                cx.quit();
                return;
            }
        };
        cx.spawn(async move |cx| {
            let outcome = async {
                let mut cases = Vec::new();
                for scenario in SCENARIOS {
                    handle.update(cx, |_, window, _| platform::set_geometry(window, None,
                        Some((f64::from(scenario.width), 640.))).map_err(|error| anyhow!(error)))??;
                    Timer::after(Duration::from_millis(100)).await;
                    let rects = handle.update(cx, |menu, window, cx| configure(menu, window, scenario, cx))??;
                    draw(handle, cx)?;
                    Timer::after(Duration::from_millis(160)).await;
                    draw(handle, cx)?;
                    // Reset hover state shared by stable production row IDs.
                    move_and_count(handle, (1., 1.), cx)?;
                    let top = *rects.last().context("No fixture columns")?;
                    let ancestor = rects[0];
                    let left = top.x.max(ancestor.x);
                    let right = (top.x + top.width).min(ancestor.x + ancestor.width);
                    ensure!(right - left > 20., "Scenario did not overlap");
                    let x = (left + right) * 0.5;
                    let row_point = (x, top.y + 14.);
                    let padding_point = (x, top.y + 2.);
                    let visible_parent_point = (ancestor.x + 20., ancestor.y + 14.);
                    let row_count = settled_move_count(handle, row_point, scenario.depth, cx).await?;
                    let padding_count = settled_move_count(handle, padding_point, scenario.depth, cx).await?;
                    let parent_count = settled_move_count(handle, visible_parent_point, scenario.depth, cx).await?;
                    let checked = cx.update(|cx| -> anyhow::Result<Value> {
                        AnyWindowHandle::from(handle).update(cx, |_, window, _| -> anyhow::Result<()> {
                            let hwnd = platform::hwnd(window).map_err(|error| anyhow!(error))?;
                            ensure!(hwnd.0 as usize != before && foreground() != hwnd.0 as usize, "Fixture became foreground");
                            ensure!(unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } & WS_EX_NOACTIVATE.0 as isize != 0,
                                "Fixture lost WS_EX_NOACTIVATE");
                            Ok(())
                        })??;
                        isolation(&host, handle, before, cx)
                    })??;
                    let case = json!({"name":scenario.name,"width":scenario.width,"height":640,
                        "depth":scenario.depth,"rects":rects.iter().map(|r|json!({"x":r.x,"y":r.y,"width":r.width,"maxHeight":r.height})).collect::<Vec<_>>(),
                        "rowPoint":row_point,"paddingPoint":padding_point,"visibleParentPoint":visible_parent_point,
                        "afterChildRow":row_count,"afterChildPadding":padding_count,"afterVisibleParent":parent_count,
                        "rowProtected":row_count==scenario.depth,"paddingProtected":padding_count==scenario.depth,
                        "positiveControl":parent_count==1,"isolation":checked});
                    let passed = row_count == scenario.depth && padding_count == scenario.depth && parent_count == 1;
                    cases.push(case);
                    {
                        let mut report = result.lock().unwrap();
                        report["cases"] = json!(cases);
                        write_report(&report_path, &report)?;
                    }
                    ensure!(passed, "{} failed: child row={row_count}, padding={padding_count}, visible parent={parent_count}", scenario.name);
                }
                handle.update(cx, |_, window, _| platform::set_geometry(window, None,
                    Some((900., 640.))).map_err(|error| anyhow!(error)))??;
                Timer::after(Duration::from_millis(100)).await;
                let mut interaction_cases = Vec::new();
                let gestures = ROW_CASES.into_iter().map(|case| (Category::Window, case))
                    .chain(FAVORITE_CASES.into_iter().map(|case| (Category::Favor, case)));
                for (category, case) in gestures {
                    let mut checked = row_case(handle, category, case, cx).await?;
                    checked["isolation"] = cx.update(|cx| isolation(&host, handle, before, cx))??;
                    checked["passed"] = json!(true);
                    interaction_cases.push(checked);
                    let mut report = result.lock().unwrap();
                    report["interactionCases"] = json!(interaction_cases);
                    write_report(&report_path, &report)?;
                }
                let mut switching = hover_switch_case(handle, cx).await?;
                switching["isolation"] = cx.update(|cx| isolation(&host, handle, before, cx))??;
                {
                    let mut report = result.lock().unwrap();
                    report["hoverSwitchCase"] = switching;
                    write_report(&report_path, &report)?;
                }
                let mut windows = window_switch_case(handle, cx).await?;
                windows["isolation"] = cx.update(|cx| isolation(&host, handle, before, cx))??;
                {
                    let mut report = result.lock().unwrap();
                    report["windowSwitchCase"] = windows;
                    write_report(&report_path, &report)?;
                }
                let mut deletion = clip_delete_acceptance_case(handle, cx)?;
                deletion["isolation"] = cx.update(|cx| isolation(&host, handle, before, cx))??;
                deletion["passed"] = json!(true);
                {
                    let mut report = result.lock().unwrap();
                    report["acceptanceCases"] = json!([deletion]);
                    write_report(&report_path, &report)?;
                }
                let mut successful_replies = Vec::new();
                for control in [true, false] {
                    start_setting_click(handle, control, cx)?;
                    for _ in 0..100 {
                        Timer::after(Duration::from_millis(50)).await;
                        if !handle.update(cx, |menu, _, _| menu.action_task.is_some())? {
                            break;
                        }
                    }
                    let mut checked = finish_setting_click(handle, control, cx)?;
                    checked["isolation"] = cx.update(|cx| isolation(&host, handle, before, cx))??;
                    checked["passed"] = json!(true);
                    successful_replies.push(checked);
                    let mut report = result.lock().unwrap();
                    report["successfulReplyCases"] = json!(successful_replies);
                    write_report(&report_path, &report)?;
                }
                open_menu_settings(handle, cx)?;
                Timer::after(Duration::from_millis(200)).await;
                let previous = click_grouping_setting(handle, cx)?;
                for _ in 0..100 {
                    Timer::after(Duration::from_millis(50)).await;
                    if !handle.update(cx, |menu, _, _| menu.category_task.is_some())? {
                        break;
                    }
                }
                draw(handle, cx)?;
                let mut checked = finish_grouping_setting(handle, &previous, &settings_file, cx)?;
                checked["isolation"] = cx.update(|cx| isolation(&host, handle, before, cx))??;
                checked["passed"] = json!(true);
                open_menu_settings(handle, cx)?;
                Timer::after(Duration::from_millis(200)).await;
                click_category_control(handle, (84., 21.), cx)?;
                ensure!(handle.update(cx, |menu, _, _| menu.settings_general)?, "General tab not selected");
                let dimensions = check_live_dimensions(handle, &settings_file, cx)?;
                dispatch_left_click(handle, point(px(5.), px(5.)), cx)?;
                ensure!(handle.update(cx, |menu, _, _| !menu.settings_open && menu.session.is_some())?,
                    "Outside click should close just the settings panel");
                open_menu_settings(handle, cx)?;
                Timer::after(Duration::from_millis(200)).await;
                click_category_control(handle, (84., 21.), cx)?;
                // Hide Bookmarks, Favorites, Files and Clipboard. Only hiding
                // the current Window tab should require a new core session.
                for offset in [(64., 124.), (272., 90.), (170., 90.), (272., 124.)] {
                    click_category_control(handle, offset, cx)?;
                }
                ensure!(handle.update(cx, |menu, _, _| !menu.busy && menu.visible_categories == [Category::Window, Category::Text])?,
                    "Editing other tabs reloaded the menu or lost the selection");
                click_category_control(handle, (64., 90.), cx)?;
                for _ in 0..100 {
                    Timer::after(Duration::from_millis(50)).await;
                    if !handle.update(cx, |menu, _, _| menu.category_task.is_some())? { break; }
                }
                ensure!(handle.update(cx, |menu, _, _| menu.settings_open && menu.settings_general
                    && menu.category == Category::Text && menu.strip_rect(menu.overlay_size()).height == 0.)?,
                    "Single remaining menu did not replace the active category with its editor still open");
                click_category_control(handle, (170., 124.), cx)?; // Last tab cannot be unchecked.
                ensure!(handle.update(cx, |menu, _, _| menu.settings_open && menu.visible_categories == [Category::Text])?,
                    "Clicking the last tab should keep it selected and the flyout open");
                click_category_control(handle, (64., 90.), cx)?;
                let config: Value = serde_json::from_slice(&fs::read(&settings_file)?)?;
                ensure!(config["VisibleCategories"] == "window,text", "Failed to restore Window from the flyout: {}", config["VisibleCategories"]);
                ensure!(handle.update(cx, |menu, _, cx| menu.handle_key("escape", true, false, cx)
                    && !menu.settings_open && menu.session.is_some())?, "Escape should close just the settings panel");
                handle.update(cx, |menu, _, cx| { menu.retire(cx); cx.notify(); })?;
                let categories = json!({"name":"in-menu-category-selection","passed":true,
                    "persisted":config["VisibleCategories"],"isolation":cx.update(|cx| isolation(&host, handle, before, cx))??});
                {
                    let mut report = result.lock().unwrap();
                    report["settingsCases"] = json!([checked, dimensions, categories]);
                    write_report(&report_path, &report)?;
                }
                result.lock().unwrap()["uiHandlerRoutingVerified"] = json!(true);
                Ok::<(), anyhow::Error>(())
            }.await;
            {
                let mut report = result.lock().unwrap();
                report["complete"] = json!(true);
                report["passed"] = json!(outcome.is_ok());
                report["foregroundBefore"] = json!(before);
                report["foregroundAfter"] = json!(foreground());
                report["foregroundPreserved"] = json!(foreground() == before);
                if let Err(error) = outcome { report["error"] = json!(format!("{error:#}")); }
                if let Err(error) = write_report(&report_path, &report) { eprintln!("Fixture report failed: {error:#}"); }
            }
            let _ = cx.update(|cx| cx.quit());
        }).detach();
    });
    let report = completed.lock().unwrap();
    ensure!(
        report["passed"] == true && report["complete"] == true,
        "Collision regression failed; see {}: {}",
        locations.report.display(),
        report["error"]
    );
    println!(
        "4 collision/hover, 24 UI handler routing, 2 popup switches, 1 delete acceptance, 2 successful replies and 3 persisted menu-setting cases passed (OS activation not tested): {}",
        locations.report.display()
    );
    Ok(())
}
