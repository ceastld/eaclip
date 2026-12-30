//! The favorites page and panel both own focus while their menus are open.
//! Offer a single explicit choice from a snapshot instead of guessing a browser.
use std::sync::Arc;

use crate::{preview::ThemeTokens, view::color};
use cliphost_core::{
    host::{FavoriteOpenPages, HostState},
    i18n::tr,
};
use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, Context, UniformListScrollHandle, Window,
};
use serde_json::{json, Value};

#[derive(Clone)]
pub(crate) struct OpenPages {
    parent: String,
    result: Option<Result<Arc<FavoriteOpenPages>, String>>,
    rows: Arc<Vec<usize>>,
    scroll: UniformListScrollHandle,
}

pub(crate) struct Choice {
    rows: Arc<Vec<usize>>,
    index: usize,
}

fn matching(pages: &[(String, String)], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    pages
        .iter()
        .enumerate()
        .filter_map(|(index, (title, url))| {
            (query.is_empty()
                || title.to_lowercase().contains(&query)
                || url.to_lowercase().contains(&query))
            .then_some(index)
        })
        .collect()
}

impl OpenPages {
    pub(crate) fn new(parent: String) -> Self {
        Self {
            parent,
            result: None,
            rows: Arc::default(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub(crate) fn finish(&mut self, result: Result<FavoriteOpenPages, String>, query: &str) {
        self.result = Some(result.map(Arc::new));
        self.filter(query);
    }

    pub(crate) fn filter(&mut self, query: &str) {
        if let Some(Ok(pages)) = &self.result {
            self.rows = Arc::new(matching(pages.pages(), query));
            self.scroll = UniformListScrollHandle::new();
        }
    }

    pub(crate) fn save(
        &self,
        choice: Choice,
        current_parent: &str,
    ) -> Option<impl FnOnce(Arc<HostState>) -> Result<Value, String> + Send + 'static> {
        // A delayed click from another search, folder or presentation must
        // not resolve the same screen position against a new set of rows.
        if self.parent != current_parent || !Arc::ptr_eq(&self.rows, &choice.rows) {
            return None;
        }
        let snapshot = self.result.as_ref()?.as_ref().ok()?.clone();
        let parent = self.parent.clone();
        let index = choice.index;
        Some(move |host: Arc<HostState>| {
            host.favor_add_open_page(&snapshot, index, &json!({"parentId":parent}))
        })
    }

    pub(crate) fn list<V: 'static>(
        &self,
        t: &ThemeTokens,
        cx: &Context<V>,
        pick: fn(&mut V, Choice, &mut Window, &mut Context<V>),
    ) -> AnyElement {
        let status = div().text_size(px(12.)).text_color(color(&t.text_muted));
        let pages = match &self.result {
            None => {
                return status
                    .child(tr("正在获取打开的页面…", "Loading open pages…"))
                    .into_any_element()
            }
            Some(Err(err)) => {
                return status
                    .text_color(color(&t.error))
                    .child(err.clone())
                    .into_any_element()
            }
            Some(Ok(pages)) if pages.pages().is_empty() => {
                return status
                    .child(tr("没有可添加的普通网页", "No eligible web pages"))
                    .into_any_element();
            }
            Some(Ok(_)) if self.rows.is_empty() => {
                return status
                    .child(tr("没有匹配的页面", "No matching pages"))
                    .into_any_element();
            }
            Some(Ok(pages)) => pages.clone(),
        };
        let owner = cx.weak_entity();
        let rows = self.rows.clone();
        let height = rows.len().min(4) as f32 * 46.;
        let (hover, muted) = (color(&t.hover), color(&t.text_muted));
        uniform_list("favorite-open-pages", rows.len(), move |range, _, _| {
            range
                .map(|row| {
                    let index = rows[row];
                    let (title, url) = &pages.pages()[index];
                    let rows = rows.clone();
                    let owner = owner.clone();
                    div()
                        .id(("favorite-open-page", index))
                        .h(px(46.))
                        .w_full()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .px_2()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .child(div().truncate().text_size(px(13.)).child(title.clone()))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(muted)
                                .child(url.clone()),
                        )
                        .on_click(move |_, window, cx| {
                            let choice = Choice {
                                rows: rows.clone(),
                                index,
                            };
                            let _ = owner.update(cx, |view, cx| pick(view, choice, window, cx));
                        })
                })
                .collect()
        })
        .track_scroll(self.scroll.clone())
        .h(px(height))
        .min_h(px(46.))
        .w_full()
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filtering_preserves_snapshot_indices_for_duplicate_titles_and_urls() {
        let entries = [
            ("Same".into(), "https://example.invalid/one".into()),
            ("Same".into(), "https://example.invalid/Two".into()),
            ("Final".into(), "https://example.invalid/one".into()),
        ];
        assert_eq!(matching(&entries, " SAME "), [0, 1]);
        assert_eq!(matching(&entries, "/two"), [1]);
        assert_eq!(matching(&entries, "one"), [0, 2]);
        assert_eq!(matching(&entries, "  "), [0, 1, 2]);
        assert!(matching(&entries, "missing").is_empty());
    }
}
