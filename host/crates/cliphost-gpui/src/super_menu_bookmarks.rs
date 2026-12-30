//! Browser bookmark setup and deletion confirmation.
//! Installation belongs to the host. Dropping the menu only stops observation.

use super::*;
use cliphost_core::bookmarks::BookmarkSources;

/// Keep the exact registered command, not a URL reconstructed from the label.
/// Each new prompt owns a distinct Rc, even when reopened on the same row.
pub(super) struct DeleteRequest {
    entry: u64,
    node: Value,
}

impl DeleteRequest {
    fn valid(&self, columns: &[Column]) -> bool {
        let node = &self.node;
        node["role"] == "bookmark-delete" && enabled(node)
            && node["id"].as_str().is_some_and(|s| !s.is_empty())
            && node["payload"]["managed"] != true
            && node["payload"]["browserInstanceId"].as_str().is_some_and(|s| !s.is_empty())
            && node["payload"]["id"].as_str().is_some_and(|s| !s.is_empty())
            && node["payload"]["url"].as_str().is_some_and(|s| !s.trim().is_empty())
            && columns.iter().any(|column| column.entry == self.entry
                && column.collection == "context-menu" && !column.loading
                && column.items.contains(node))
    }

    fn consume(self: &Rc<Self>, pending: &mut Option<Rc<Self>>) -> bool {
        pending.take_if(|current| Rc::ptr_eq(self, current)).is_some()
    }
}

impl SuperMenuWindow {
    pub(super) fn confirm_bookmark_delete(&mut self, index: usize, node: Value, cx: &mut Context<Self>) {
        let Some(column) = self.columns.get(index) else { return };
        let request = DeleteRequest { entry: column.entry, node };
        if !request.valid(&self.columns) || self.kill_confirm.is_some() {
            return;
        }
        self.cancel_file_preview();
        self.bookmark_delete = Some(Rc::new(request));
        cx.notify();
    }

    pub(super) fn bookmark_delete_card(
        &self, size: (f32, f32), anchor: (f32, f32), cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let request = self.bookmark_delete.as_ref()?.clone();
        let payload = &request.node["payload"];
        let title = payload["title"].as_str().filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| tr("未命名书签", "Untitled bookmark")).to_owned();
        let url = text(payload, "url");
        let t = self.tokens.theme(self.dark);
        let danger = color(&t.error);
        let width = 372.0_f32.min((size.0 - EDGE * 2.0).max(1.0));
        let x = anchor.0.clamp(EDGE, (size.0 - width - EDGE).max(EDGE));
        let y = anchor.1.clamp(EDGE, (size.1 - 196.0 - EDGE).max(EDGE));
        let key = self.session.clone();
        let presentation = self.value_presentation;
        let outside = request.clone();
        let cancel = request.clone();
        // Cover the cascade while the pointer moves to the confirmation. A
        // hover in the parent column must not replace the command underneath.
        let backdrop = div().id("super-bookmark-delete-backdrop").absolute().size_full().occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(move |menu, _, _, cx| {
                cx.stop_propagation();
                if outside.consume(&mut menu.bookmark_delete) {
                    menu.content_pointer();
                    cx.notify();
                }
            }));
        let target_line = |id: &'static str, value: String, fg: Hsla| {
            div().id(id).overflow_hidden().whitespace_nowrap().text_ellipsis()
                .text_size(px(12.0)).line_height(px(18.0)).text_color(fg)
                .tooltip(crate::settings::settings_help(value.clone(), t.clone())).child(value)
        };
        let card = self.panel("super-bookmark-delete").occlude().absolute()
            .left(px(x)).top(px(y)).w(px(width)).p(px(16.0)).gap(px(9.0))
            .on_mouse_down(MouseButton::Left, cx.listener(|menu, _, _, cx| {
                menu.content_pointer();
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|menu, _, _, cx| {
                menu.content_pointer();
                cx.stop_propagation();
            }))
            .child(div().text_size(px(14.0)).font_weight(gpui::FontWeight::SEMIBOLD)
                .child(tr("从浏览器删除这条书签？", "Delete this bookmark from your browser?")))
            .child(div().flex().flex_col().min_w_0().p(px(8.0)).rounded(px(6.0))
                .bg(color(&t.tertiary))
                .child(target_line("bookmark-target-title", title, color(&t.text)))
                .child(target_line("bookmark-target-url", url, color(&t.text_secondary))))
            .child(div().text_size(px(12.0)).line_height(px(17.0)).text_color(color(&t.text_secondary))
                .child(tr("删除操作可能同步到其他设备。", "This deletion may sync to other devices.")))
            .child(div().flex().justify_end().gap(px(8.0))
                .child(self.button("super-bookmark-delete-cancel", tr("取消", "Cancel"))
                    .on_click(cx.listener(move |menu, _, _, cx| {
                        cx.stop_propagation();
                        if cancel.consume(&mut menu.bookmark_delete) {
                            cx.notify();
                        }
                    })))
                .child(self.button("super-bookmark-delete-accept", tr("删除书签", "Delete bookmark"))
                    .text_color(danger).border_color(danger.opacity(0.45))
                    .on_click(cx.listener(move |menu, event: &gpui::ClickEvent, _, cx| {
                        cx.stop_propagation();
                        if event.click_count() > 1 || !menu.render_current(&key, presentation)
                            || !request.consume(&mut menu.bookmark_delete)
                        {
                            return;
                        }
                        cx.notify();
                        if !request.valid(&menu.columns) {
                            menu.status = tr("书签已变更，请重新选择。", "The bookmark changed. Select it again.").into();
                        } else if !menu.busy {
                            menu.dispatch_command(request.node.clone(), json!({"confirmBookmarkDelete": true}), false, cx);
                        }
                    }))));
        Some(backdrop.child(card).into_any_element())
    }
}

pub(super) const INSTALL: &str = "bookmark-connector-install";
const CHOOSE: &str = "bookmark-choose";
const PROBE_INTERVAL: Duration = Duration::from_secs(3);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(300);

#[derive(Default)]
pub(super) struct Setup {
    status: (bool, String),
    watch: Option<Task<()>>,
}

impl Setup {
    pub(super) fn installing(&self) -> bool {
        self.status.0
    }

    fn failed(&self) -> bool {
        !self.installing() && !self.status.1.is_empty()
    }

    pub(super) fn prepare_install_row(&self, node: &mut Value) {
        if node["role"] != INSTALL {
            return;
        }
        if self.installing() {
            node["isEnabled"] = json!(false);
            node["title"] = json!(tr("正在安装本机连接器…", "Installing desktop connector…"));
        } else if self.failed() {
            node["title"] = json!(tr("重试安装本机连接器", "Retry installation"));
        }
    }
}

pub(super) fn header_height(category: Category, col: &Column) -> f32 {
    if category == Category::Bookmarks && col.parent.is_empty()
        && col.items.first().is_some_and(|item| {
            matches!(item["role"].as_str(), Some(INSTALL | CHOOSE | "bookmark-store" | "bookmark-install"))
        })
    {
        88.0
    } else {
        0.0
    }
}

fn waiting(root: &Column) -> bool {
    root.items.iter().any(|item| item["payload"]["waitingForBrowser"] == true)
}

// A visible profile alone doesn't imply permission to read its bookmarks.
// Only refresh roots explicitly waiting for the broker or a browser. Keep a
// saved offline profile selected even if other profiles come and go.
fn should_refresh(root: &Column, sources: &BookmarkSources) -> bool {
    if !waiting(root) {
        return false;
    }
    let Some(error) = sources.error else {
        return sources.current.is_some();
    };
    let install = root.items.iter().any(|node| node["role"] == INSTALL);
    if error.needs_connector() {
        return !install;
    }
    if install && error.waiting_for_browser() {
        return true;
    }
    !sources.profiles.is_empty() && !root.items.iter().any(|node| node["role"] == CHOOSE)
}

impl SuperMenuWindow {
    /// Start once per visible setup page, and resample immediately on an
    /// accepted install command. Neither this timer nor a repaint can install.
    pub(super) fn watch_bookmark_setup(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.columns.first() else { return };
        if self.dock_waiting() || header_height(self.category, root) == 0.0 {
            return;
        }
        let Some(key) = self.session.clone() else { return };
        if self.status == root.message {
            self.status.clear();
        }
        if !waiting(root) {
            return;
        }
        let install = root.items.iter().any(|node| node["role"] == INSTALL);
        if install {
            self.bookmark_setup.status = self.host.bookmark_connector_status();
        }
        let mut installing = self.bookmark_setup.installing();
        self.bookmark_setup.watch = Some(cx.spawn(async move |this, cx| {
            loop {
                gpui::Timer::after(if installing { PROGRESS_INTERVAL } else { PROBE_INTERVAL }).await;
                let Ok(Some(active)) = this.update(cx, |menu, cx| {
                    if !menu.current(&key) || menu.dock_waiting() {
                        return None;
                    }
                    if install {
                        let status = menu.host.bookmark_connector_status();
                        if menu.bookmark_setup.status != status {
                            menu.bookmark_setup.status = status;
                            cx.notify();
                        }
                    }
                    if !menu.busy && !menu.bookmark_setup.installing() {
                        menu.fetch_bookmark_sources(cx);
                    }
                    Some(menu.bookmark_setup.installing())
                }) else { break };
                installing = active;
            }
        }));
    }

    /// The gear panel and the connection watcher share a single in-flight
    /// query. An unchanged result neither repaints nor replaces the session.
    pub(super) fn fetch_bookmark_sources(&mut self, cx: &mut Context<Self>) {
        if self.bookmark_sources_task.is_some() {
            return;
        }
        let Some(key) = self.session.clone() else { return };
        let host = self.host.clone();
        self.bookmark_sources_task = Some(cx.spawn(async move |this, cx| {
            let sources = cx.background_executor().spawn(async move { host.bookmark_sources() }).await;
            let _ = this.update(cx, |menu, cx| {
                if menu.session.as_ref() != Some(&key) {
                    return;
                }
                menu.bookmark_sources_task = None;
                if !menu.current(&key) || menu.dock_waiting() || menu.category != Category::Bookmarks {
                    return;
                }
                if !menu.busy && !menu.bookmark_setup.installing()
                    && menu.columns.first().is_some_and(|root| should_refresh(root, &sources))
                {
                    menu.change_category(Category::Bookmarks, cx);
                } else if menu.bookmark_sources.borrow().as_ref() != Some(&sources) {
                    menu.bookmark_sources.replace(Some(sources));
                    if menu.settings_open {
                        cx.notify();
                    }
                }
            });
        }));
    }

    pub(super) fn bookmark_setup_header(&self, root: &Column, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.tokens.theme(self.dark);
        let setup = &self.bookmark_setup;
        let (title, note, fg) = if setup.installing() {
            (tr("正在安装", "Installing"), &setup.status.1, &t.accent)
        } else if setup.failed() {
            (tr("连接器安装失败", "Installation failed"), &setup.status.1, &t.error)
        } else {
            (tr("连接浏览器书签", "Connect bookmarks"), &root.message, &t.text)
        };
        let mut heading = div().flex().items_center().gap(px(6.0)).child(
            div().flex_1().min_w_0().text_size(px(13.0)).line_height(px(20.0))
                .font_weight(gpui::FontWeight::SEMIBOLD).text_color(color(fg))
                .overflow_hidden().whitespace_nowrap().text_ellipsis().child(title),
        );
        if !setup.installing() {
            let key = self.session.clone();
            let presentation = self.value_presentation;
            let hover = color(&t.hover);
            heading = heading.child(
                div().id("super-bookmark-retry").flex_none().px(px(6.0)).rounded(px(5.0))
                    .text_size(px(11.0)).line_height(px(20.0)).text_color(color(&t.accent))
                    .cursor_pointer().hover(move |style| style.bg(hover))
                    .child(tr("重新检测", "Check again"))
                    .on_click(cx.listener(move |menu, _, _, cx| {
                        if menu.render_current(&key, presentation) && !menu.bookmark_setup.installing() {
                            menu.change_category(Category::Bookmarks, cx);
                        }
                    })),
            );
        }
        div().flex().flex_col().flex_none().gap(px(4.0))
            .px(px(8.0)).pt(px(5.0)).pb(px(6.0)).mb(px(4.0))
            .border_b_1().border_color(color(&t.border))
            .child(heading)
            .child(div().id("super-bookmark-detail").text_size(px(12.0)).line_height(px(16.0))
                .text_color(color(&t.text_secondary)).line_clamp(3)
                .child(note.clone()).tooltip(crate::settings::settings_help(note.clone(), t.clone())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cliphost_core::bookmarks::{BookmarkConnection, BookmarkError};

    fn page(role: &str, waiting: bool) -> Column {
        let item = json!({"role":role, "payload":{"waitingForBrowser":waiting}});
        Column::from_page(String::new(), "children", 0., &json!({"items":[item]}))
    }

    fn sources(error: BookmarkError) -> BookmarkSources {
        BookmarkSources { error: Some(error), ..Default::default() }
    }

    fn connected() -> BookmarkSources {
        BookmarkSources {
            profiles: vec![BookmarkConnection {
                browser_instance_id: "edge1".into(),
                name: "Edge".into(),
            }],
            current: Some(0),
            error: None,
        }
    }

    #[test]
    fn delete_confirmation_is_single_use_and_bound_to_the_original_popup() {
        let item = json!({
            "role":"bookmark-delete", "id":"delete-command", "isEnabled":true,
            "payload":{"id":"123", "title":"Example", "url":"https://example.org/", "browserInstanceId":"edge1"}
        });
        let context = Column::from_page(
            "bookmark-row".into(), "context-menu", 0., &json!({"items":[item]}),
        );
        let prompt = || Rc::new(DeleteRequest { entry: context.entry, node: item.clone() });
        let first = prompt();
        assert!(first.valid(std::slice::from_ref(&context)));
        let mut pending = Some(first.clone());
        assert!(first.consume(&mut pending));
        assert!(!first.consume(&mut pending));
        let next = prompt();
        pending = Some(next.clone());
        assert!(!first.consume(&mut pending), "a delayed click cannot confirm a new prompt");
        assert!(next.consume(&mut pending));
        assert!(!next.consume(&mut pending), "cancel also retires the prompt");

        let mut changed = context.clone();
        changed.items[0]["payload"]["browserInstanceId"] = json!("edge2");
        assert!(!first.valid(&[changed]));
        let mut replaced = context.clone();
        replaced.entry = replaced.entry.wrapping_add(1);
        assert!(!first.valid(&[replaced]));
        for (field, value) in [("isEnabled", json!(false)), ("role", json!("bookmark-copy"))] {
            let mut invalid = context.clone();
            invalid.items[0][field] = value;
            let request = DeleteRequest { entry: invalid.entry, node: invalid.items[0].clone() };
            assert!(!request.valid(&[invalid]));
        }
        for (field, value) in [("managed", json!(true)), ("url", json!("")), ("browserInstanceId", Value::Null)] {
            let mut invalid = context.clone();
            invalid.items[0]["payload"][field] = value;
            let request = DeleteRequest { entry: invalid.entry, node: invalid.items[0].clone() };
            assert!(!request.valid(&[invalid]));
        }
        assert!(!first.valid(&[]));
    }

    #[test]
    fn installation_never_replays_or_disables_the_store_command() {
        let mut setup = Setup { status: (true, "downloading".into()), ..Default::default() };
        let command = json!({"role":INSTALL, "title":"Install", "isEnabled":true});
        let mut busy = command.clone();
        setup.prepare_install_row(&mut busy);
        assert!(!enabled(&busy));
        let mut store = json!({"role":"bookmark-store", "isEnabled":true});
        setup.prepare_install_row(&mut store);
        assert!(enabled(&store));

        setup.status = (false, "failed".into());
        let mut retry = command.clone();
        setup.prepare_install_row(&mut retry);
        assert!(enabled(&retry));
        assert_ne!(retry["title"], command["title"]);
        assert!(enabled(&command), "the registry command is unchanged");
    }

    #[test]
    fn refresh_on_connection_changes_but_not_on_permission_or_empty_bookmark_pages() {
        let install = page(INSTALL, true);
        let store = page("bookmark-store", true);
        let offline = sources(BookmarkError::ConnectorOffline);
        let waiting = sources(BookmarkError::NoBrowser);
        assert!(!should_refresh(&install, &offline));
        assert!(should_refresh(&install, &waiting));
        assert!(!should_refresh(&store, &waiting));
        assert!(should_refresh(&store, &offline));
        assert!(should_refresh(&store, &connected()));
        assert!(!should_refresh(&page("bookmark-store", false), &connected()));
        let empty = Column::from_page(String::new(), "children", 0., &json!({"items":[]}));
        assert!(!should_refresh(&empty, &connected()));
        assert_eq!(header_height(Category::Bookmarks, &empty), 0.);
        assert_eq!(header_height(Category::Favor, &install), 0.);
        assert!(header_height(Category::Bookmarks, &install) > 0.);
    }

    #[test]
    fn other_profiles_do_not_replace_an_offline_selection_or_loop_the_picker() {
        let picker = page(CHOOSE, true);
        let mut other = connected();
        other.current = None;
        other.error = Some(BookmarkError::ProfileOffline);
        assert!(!should_refresh(&picker, &other));
        assert!(!should_refresh(&picker, &sources(BookmarkError::NoBrowser)));
        assert!(should_refresh(&picker, &connected()));
        other.error = Some(BookmarkError::ChooseProfile);
        assert!(should_refresh(&page("bookmark-store", true), &other));
        assert!(!should_refresh(&page(CHOOSE, false), &other));
    }
}
