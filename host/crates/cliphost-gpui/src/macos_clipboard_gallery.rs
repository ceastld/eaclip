//! The Mac media tab uses the same caption, time filter and design tokens as
//! clipboard history. RustShot owns every media handle and operation.
use super::{color, preference_tooltip, ClipboardPreview, HostState};
use crate::{
    crisp_svg::svg,
    input::{InputColors, SearchEvent, SearchInput},
    macos_capture_feature as feature,
    preview::{DesignTokens, ThemeTokens},
};
use cliphost_core::i18n::tr;
use gpui::{
    div, img, prelude::*, px, App, Context, Entity, FocusHandle, KeyDownEvent, RenderImage,
    ScrollStrategy, Subscription, Task, Timer, UniformListScrollHandle, Window,
};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[cfg(target_os = "macos")]
use rustshot::{macos_gallery::embedded as files, macos_pin::embedded as pins};

#[path = "macos_gallery_dimensions.rs"]
mod dimensions;
#[cfg(any(test, debug_assertions))]
#[path = "macos_gallery_fixtures.rs"]
mod fixtures;
#[path = "macos_gallery_menu.rs"]
mod menu;
#[path = "macos_gallery_pick.rs"]
mod pick;
#[path = "macos_gallery_rows.rs"]
mod rows;
#[path = "macos_gallery_selection.rs"]
mod selection;
#[path = "macos_gallery_session.rs"]
mod session;
#[path = "macos_gallery_settings.rs"]
mod settings;
#[cfg(any(test, debug_assertions))]
use fixtures::{sample_image, sample_rows};
use selection::{Batch, Selection};

#[derive(Clone, Debug)]
enum Origin {
    #[cfg(target_os = "macos")]
    File(files::Entry),
    #[cfg(target_os = "macos")]
    Pin(pins::Entry),
    #[cfg(any(test, debug_assertions))]
    Sample(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Image,
    Gif,
    Movie,
    TextPin,
    ImagePin,
}

#[derive(Clone, Debug)]
struct Row {
    key: String,
    label: String,
    added: i64,
    size: u64,
    kind: Kind,
    closed: bool,
    starred: bool,
    origin: Origin,
}

impl Row {
    fn is_pin(&self) -> bool {
        matches!(self.kind, Kind::ImagePin | Kind::TextPin)
    }

    fn description(&self) -> &'static str {
        match self.kind {
            Kind::Image => tr("图片", "Image"),
            Kind::Gif => "GIF",
            Kind::Movie => tr("视频", "Video"),
            Kind::TextPin => tr("文字贴图", "Text pin"),
            Kind::ImagePin => tr("图片贴图", "Image pin"),
        }
    }

    fn local_time(&self) -> Option<chrono::DateTime<chrono::Local>> {
        chrono::DateTime::from_timestamp(self.added, 0)
            .filter(|_| self.added > 0)
            .map(|dt| dt.with_timezone(&chrono::Local))
    }

    fn date(&self) -> String {
        self.local_time()
            .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default()
    }

    #[cfg(test)]
    fn matches(&self, category: Category, range: Dates, terms: &[String]) -> bool {
        self.matches_on(category, range, terms, chrono::Local::now().date_naive())
    }

    fn matches_on(
        &self,
        category: Category,
        range: Dates,
        terms: &[String],
        today: chrono::NaiveDate,
    ) -> bool {
        use chrono::Datelike;
        let included = match category {
            Category::Library => !self.is_pin(),
            Category::Images => matches!(self.kind, Kind::Image | Kind::Gif),
            Category::Videos => self.kind == Kind::Movie,
            Category::Starred => self.starred && !self.is_pin(),
            Category::Pins => self.is_pin() && !self.closed,
            Category::Closed => self.is_pin() && self.closed,
        };
        if !included {
            return false;
        }
        if range != (None, None) {
            let Some(time) = u64::try_from(self.added)
                .ok()
                .filter(|t| *t != 0)
                .and_then(|t| UNIX_EPOCH.checked_add(Duration::from_secs(t)))
            else {
                return false;
            };
            if range.0.is_some_and(|start| time < start) || range.1.is_some_and(|end| time >= end) {
                return false;
            }
        }
        if terms.is_empty() {
            return true;
        }
        let kind = match self.kind {
            Kind::Movie => "录屏 视频 recording video",
            Kind::Image => "截图 图片 capture image",
            Kind::Gif => "图片 image",
            _ => "",
        };
        // Compare local calendar days, even across short/long DST days.
        let date = self
            .local_time()
            .map(|dt| {
                let relative = match (today - dt.date_naive()).num_days() {
                    0 => "今天 today",
                    1 => "昨天 yesterday",
                    2..=6 => [
                        "周一 monday",
                        "周二 tuesday",
                        "周三 wednesday",
                        "周四 thursday",
                        "周五 friday",
                        "周六 saturday",
                        "周日 sunday",
                    ][dt.weekday().num_days_from_monday() as usize],
                    _ => "",
                };
                format!(
                    "{} {relative}",
                    dt.format("%Y-%m-%d %H:%M %Y年%-m月%-d日 %b %-d")
                )
            })
            .unwrap_or_default();
        let star = if self.starred { "星标 starred" } else { "" };
        let haystack = format!("{} {} {kind} {date} {star}", self.label, self.description())
            .replace('/', "-")
            .to_lowercase();
        terms.iter().all(|term| haystack.contains(term))
    }

    fn actions(&self, masked: bool) -> &'static [Action] {
        use Action::*;
        if self.closed {
            return &[Restore];
        }
        match self.kind {
            Kind::Image => &[Preview, Copy, Pin, Edit, Star],
            Kind::Movie if !masked && (1..=512 * 1024 * 1024).contains(&self.size) => {
                &[Preview, Copy, Convert, SaveMovie, Star]
            }
            Kind::Movie if !masked && self.size > 0 => &[Preview, Copy, SaveMovie, Star],
            Kind::Gif | Kind::Movie => &[Preview, Copy, Star],
            Kind::ImagePin | Kind::TextPin => &[Locate, Copy, Duplicate],
        }
    }
}

#[cfg(target_os = "macos")]
impl From<files::Entry> for Row {
    fn from(entry: files::Entry) -> Self {
        Self {
            key: format!("file:{}", entry.key),
            label: entry.name.clone(),
            added: entry.added,
            size: entry.size,
            kind: match entry.kind {
                files::Kind::Image => Kind::Image,
                files::Kind::Gif => Kind::Gif,
                files::Kind::Movie => Kind::Movie,
            },
            closed: false,
            starred: entry.starred,
            origin: Origin::File(entry),
        }
    }
}

#[cfg(target_os = "macos")]
impl From<pins::Entry> for Row {
    fn from(entry: pins::Entry) -> Self {
        Self {
            key: format!("pin:{}:{}", entry.closed, entry.key),
            label: entry.name.clone(),
            added: entry.added,
            size: 0,
            kind: match entry.kind {
                pins::Kind::Image => Kind::ImagePin,
                pins::Kind::Text => Kind::TextPin,
            },
            closed: entry.closed,
            starred: false,
            origin: Origin::Pin(entry),
        }
    }
}

type Dates = (Option<SystemTime>, Option<SystemTime>);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
enum Category {
    #[default]
    Library,
    Images,
    Videos,
    Pins,
    Closed,
    Starred,
}

impl Category {
    fn pins(self) -> bool {
        matches!(self, Self::Pins | Self::Closed)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Page {
    Clipboard,
    Settings { pins: bool },
}

impl Page {
    fn allows(self, category: Category) -> bool {
        match self {
            Self::Clipboard => true,
            Self::Settings { pins } => category.pins() == pins,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action {
    Preview,
    Convert,
    SaveMovie,
    Copy,
    Pin,
    Edit,
    Star,
    Locate,
    Duplicate,
    Restore,
    Batch(Batch),
    Pick(Batch),
}

// Only visible rows and a single row of prefetch on both sides may request
// thumbnails. A full catalog can contain thousands of large originals.
const MAX_THUMBS: usize = 72;
const PARALLEL: usize = 3;
fn visible_window(rows: Range<usize>, columns: usize, count: usize) -> Range<usize> {
    let first = rows
        .start
        .saturating_sub(1)
        .saturating_mul(columns)
        .min(count);
    let end = rows
        .end
        .saturating_add(1)
        .saturating_mul(columns)
        .min(count);
    first..end.min(first + MAX_THUMBS)
}

fn thumbnail(bytes: Vec<u8>) -> Option<Arc<RenderImage>> {
    if bytes.len() > 512 * 1024 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let mut input =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(240);
    limits.max_image_height = Some(240);
    limits.max_alloc = Some(2 * 1024 * 1024);
    input.limits(limits);
    let mut pixels = input.decode().ok()?.into_rgba8();
    for p in pixels.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Stamp {
    feature: u64,
    revision: u64,
    masked: bool,
    presentation: (isize, u64, u64, bool),
}

pub(super) struct Panel {
    host: Option<Arc<HostState>>,
    page: Option<Page>,
    session: Option<session::Session>,
    search: Entity<SearchInput>,
    focus: FocusHandle,
    _input: Subscription,
    poll: Option<Task<()>>,
    tokens: Option<DesignTokens>,
    search_style: Option<(bool, bool, String, String, String, String, f32, f32)>,
    dark: bool,
    width: f32,
    list: bool,
    category: Category,
    query: String,
    range: Dates,
    scroll: UniformListScrollHandle,
    stamp: Option<Stamp>,
    generation: u64,
    // A rendered card also carries the view generation, so a click queued
    // just before filtering cannot be redirected to the next row.
    view_generation: u64,
    loading: bool,
    pending: Option<Action>,
    message: Option<String>,
    entries: Vec<Row>,
    visible: Vec<usize>,
    measurement: Option<u64>,
    dimensions: HashMap<usize, (u32, u32)>,
    selection: Selection,
    menu: Option<menu::Menu>,
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    inline_menu: Option<crate::menu::MacMenu>,
    pick: Option<pick::Picker>,
    tools_open: bool,
    wanted: Vec<usize>,
    next_viewport: Option<(u64, Range<usize>)>,
    reading: HashSet<usize>,
    cache: HashMap<usize, Option<Arc<RenderImage>>>,
    #[cfg(any(debug_assertions, test))]
    fixture: bool,
    #[cfg(all(target_os = "macos", debug_assertions))]
    sample_labels: std::cell::RefCell<Option<(gpui::TextLayout, gpui::TextLayout)>>,
}

impl Panel {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| SearchInput::new(window, cx));
        let focus = cx.focus_handle();
        #[cfg(target_os = "macos")]
        {
            let owner = cx.weak_entity();
            search.update(cx, |input, _| {
                input.bind_list_search(focus.clone(), move |cx| {
                    let owner = owner.upgrade()?;
                    let panel = owner.read(cx);
                    (panel.current(cx)
                        && panel.pending.is_none()
                        && panel.menu.is_none()
                        && (panel.page != Some(Page::Clipboard)
                            || panel.host.as_ref().is_none_or(|host| {
                                crate::input::list_search::host_available(host)
                            })))
                    .then_some(crate::input::list_search::List::Gallery)
                });
            });
        }
        let input = cx.subscribe_in(&search, window, |this, _, event, window, cx| {
            if this.stamp.is_none() {
                return;
            }
            match event {
                SearchEvent::Changed(s) => {
                    this.query = s.clone();
                    this.filter(None, cx);
                }
                SearchEvent::Submit => this.focus.focus(window),
                SearchEvent::Escape => this.escape_search(window, cx),
            }
        });
        Self {
            host: None,
            page: None,
            session: None,
            search,
            focus,
            _input: input,
            poll: None,
            tokens: None,
            search_style: None,
            dark: false,
            width: 0.,
            list: false,
            category: Category::Library,
            query: String::new(),
            range: (None, None),
            scroll: UniformListScrollHandle::new(),
            stamp: None,
            generation: 0,
            view_generation: 0,
            loading: false,
            pending: None,
            message: None,
            entries: Vec::new(),
            visible: Vec::new(),
            measurement: None,
            dimensions: HashMap::new(),
            selection: Selection::default(),
            menu: None,
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            inline_menu: None,
            pick: None,
            tools_open: false,
            wanted: Vec::new(),
            next_viewport: None,
            reading: HashSet::new(),
            cache: HashMap::new(),
            #[cfg(any(debug_assertions, test))]
            fixture: false,
            #[cfg(all(target_os = "macos", debug_assertions))]
            sample_labels: Default::default(),
        }
    }

    fn stamp_now(&self, cx: &App) -> Option<Stamp> {
        let page = self.page?;
        if !page.allows(self.category) {
            return None;
        }
        let feature = feature::epoch();
        let masked = cx.try_global::<gpui::TextPaintMask>().is_some();
        #[cfg(any(debug_assertions, test))]
        if self.fixture {
            return Some(Stamp {
                feature,
                revision: 1,
                masked,
                presentation: (0, 0, 0, true),
            });
        }
        let host = self.host.as_ref()?;
        if !feature::current(feature) || !host.capture_enabled() {
            return None;
        }
        let presentation = match page {
            Page::Clipboard => {
                if !host.native_clipboard_list_presented()
                    || host.native_clipboard_route() != "/gallery"
                {
                    return None;
                }
                host.native_clipboard_presentation_stamp()
            }
            Page::Settings { pins } => (1, self.session.as_ref()?.0, u64::from(pins), true),
        };
        #[cfg(target_os = "macos")]
        let revision = if self.category.pins() {
            pins::revision()
        } else {
            files::revision()
        };
        #[cfg(not(target_os = "macos"))]
        let revision = 0;
        Some(Stamp {
            feature,
            masked,
            revision,
            presentation,
        })
    }

    fn current(&self, cx: &App) -> bool {
        self.stamp.is_some() && self.stamp == self.stamp_now(cx)
    }

    fn clear_images(&mut self, cx: &mut App) {
        for (_, entry) in self.cache.drain() {
            if let Some(render) = entry {
                cx.defer(move |cx| {
                    cx.drop_image(render, None);
                });
            }
        }
        self.reading.clear();
        self.wanted.clear();
    }

    fn cancel(&mut self) {
        if self.pending.take().is_some() {
            #[cfg(target_os = "macos")]
            if let Some(session) = &self.session {
                session.cancel();
            }
        }
    }

    fn clear_menu(&mut self, cx: &mut App) {
        self.menu = None;
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        crate::menu::MacMenu::dismiss(&mut self.inline_menu, cx);
    }

    fn reset(&mut self, cx: &mut App) {
        self.clear_menu(cx);
        self.pick = None;
        // The generation retires this panel's reads. The other window may
        // still be using the same native catalog and decoder queue.
        self.next_viewport = None;
        self.cancel();
        self.generation = self.generation.wrapping_add(1);
        self.view_generation = self.view_generation.wrapping_add(1);
        self.stamp = None;
        self.measurement = None;
        self.dimensions.clear();
        self.loading = false;
        self.visible.clear();
        #[cfg(all(target_os = "macos", debug_assertions))]
        self.sample_labels.take();
        self.entries.clear();
        self.selection = Selection::default();
        self.tools_open = false;
        self.message = None;
        self.clear_images(cx);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let next = self.stamp_now(cx);
        // Invalidate pending writes before processing a completion for a
        // concealed list or a retired feature/permission session.
        if self.stamp.zip(next).is_none_or(|(a, b)| {
            a.feature != b.feature || a.presentation != b.presentation || a.masked != b.masked
        }) {
            self.cancel();
        }
        #[cfg(target_os = "macos")]
        if self.pending.is_some() {
            if let Some(result) = self.session.as_ref().and_then(session::Session::poll) {
                let action = self.pending.take();
                self.message = match result {
                    Ok(()) if action == Some(Action::Copy) => Some(tr("已复制", "Copied").into()),
                    Ok(()) => None,
                    Err(e) => Some(e),
                };
                cx.notify();
            }
        }
        if self.stamp != next {
            self.reload(cx);
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        // A successful batch star changes the native revision. Preserve exact
        // identities for that refresh, never positions or a partial batch.
        let selected = self
            .stamp
            .zip(self.stamp_now(cx))
            .filter(|(old, new)| {
                !self.entries.is_empty()
                    && old.feature == new.feature
                    && old.presentation == new.presentation
                    && old.masked == new.masked
            })
            .map(|_| {
                self.selection
                    .order
                    .iter()
                    .map(|i| self.entries[*i].key.clone())
                    .collect::<Vec<_>>()
            });
        self.reset(cx);
        self.stamp = self.stamp_now(cx);
        cx.notify();
        if self.stamp.is_none() {
            return;
        }
        #[cfg(any(debug_assertions, test))]
        if self.fixture {
            self.entries = sample_rows();
            if let Some(Page::Settings { pins }) = self.page {
                self.entries.retain(|row| row.is_pin() == pins);
            }
            self.filter(selected.as_deref(), cx);
            return;
        }
        #[cfg(target_os = "macos")]
        {
            if self.category.pins() {
                self.entries = pins::list().into_iter().map(Row::from).collect();
                self.filter(selected.as_deref(), cx);
                return;
            }
            let generation = self.generation;
            let view_generation = self.view_generation;
            self.loading = true;
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async {
                        files::list()
                            .map(|rows| rows.into_iter().map(Row::from).collect::<Vec<_>>())
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if generation != this.generation || !this.current(cx) {
                        return;
                    }
                    this.loading = false;
                    match result {
                        Ok(rows) => this.entries = rows,
                        Err(e) => this.message = Some(e),
                    }
                    let keep = (view_generation == this.view_generation)
                        .then_some(selected)
                        .flatten();
                    this.filter(keep.as_deref(), cx);
                });
            })
            .detach();
        }
    }

    fn filter(&mut self, keep: Option<&[String]>, cx: &mut Context<Self>) {
        self.cancel();
        self.clear_menu(cx);
        self.pick = None;
        self.tools_open = false;
        if !self.entries.is_empty() {
            self.message = None;
        }
        self.view_generation = self.view_generation.wrapping_add(1);
        self.measurement = None;
        self.dimensions.clear();
        let mut terms: Vec<_> = self
            .query
            .split_whitespace()
            .map(|word| word.replace('/', "-").to_lowercase())
            .collect();
        let sizes = dimensions::take_filters(&mut terms, self.masked(), self.category);
        let today = chrono::Local::now().date_naive();
        let candidates: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.matches_on(self.category, self.range, &terms, today))
            .map(|(i, _)| i)
            .collect();
        if !sizes.is_empty() && !candidates.is_empty() {
            self.measure_matches(candidates, sizes, keep.map(<[String]>::to_vec), cx);
        } else {
            self.publish_filter(candidates, keep, cx);
        }
    }

    fn publish_filter(
        &mut self,
        visible: Vec<usize>,
        keep: Option<&[String]>,
        cx: &mut Context<Self>,
    ) {
        self.visible = visible;
        self.selection = Selection::restore(keep, &self.entries, &self.visible);
        self.wanted.clear();
        self.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
        if keep.is_some() {
            self.keep_selection();
        }
        cx.notify();
    }

    fn escape_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.query.is_empty() {
            self.query.clear();
            self.search
                .update(cx, |input, cx| input.set_text(String::new(), window, cx));
            self.filter(None, cx);
        }
        self.focus.focus(window);
    }

    // Called by the virtual list with the current viewport. Keep the working
    // set small, and never queue the rest of the library on a long scroll.
    fn request(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        if self.stamp.is_none_or(|s| s.masked) {
            return;
        }
        let slice = visible_window(range, self.columns(), self.visible.len());
        self.wanted = self.visible[slice]
            .iter()
            .copied()
            .filter(|&i| self.entries[i].kind != Kind::TextPin)
            .collect();
        self.cache.retain(|index, image| {
            if self.wanted.contains(index) {
                return true;
            }
            if let Some(image) = image.take() {
                cx.defer(move |cx| {
                    cx.drop_image(image, None);
                });
            }
            false
        });
        self.pump(cx);
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        for &index in &self.wanted {
            if self.reading.len() >= PARALLEL {
                break;
            }
            if self.cache.contains_key(&index) || !self.reading.insert(index) {
                continue;
            }
            let origin = self.entries[index].origin.clone();
            let generation = self.generation;
            cx.spawn(async move |this, cx| {
                let current = |cx: &mut gpui::AsyncApp| {
                    this.update(cx, |p, cx| {
                        p.generation == generation && p.wanted.contains(&index) && p.current(cx)
                    })
                    .unwrap_or(false)
                };
                let image = if !current(cx) {
                    None
                } else {
                    match origin {
                        #[cfg(target_os = "macos")]
                        Origin::File(entry) => {
                            cx.background_executor()
                                .spawn(async move { files::thumbnail(&entry).and_then(thumbnail) })
                                .await
                        }
                        #[cfg(target_os = "macos")]
                        Origin::Pin(entry) => {
                            let (send, reply) = tokio::sync::oneshot::channel();
                            pins::thumbnail(&entry, move |png| {
                                let _ = send.send(png);
                            });
                            match reply.await.ok().flatten() {
                                Some(png) => {
                                    cx.background_executor()
                                        .spawn(async move { thumbnail(png) })
                                        .await
                                }
                                None => None,
                            }
                        }
                        #[cfg(any(debug_assertions, test))]
                        Origin::Sample(seed) => {
                            cx.background_executor()
                                .spawn(async move { sample_image(seed) })
                                .await
                        }
                    }
                };
                let _ = this.update(cx, |panel, cx| {
                    if generation != panel.generation {
                        return;
                    }
                    panel.reading.remove(&index);
                    if !panel.current(cx) {
                        return;
                    }
                    if panel.wanted.contains(&index) {
                        panel.cache.insert(index, image);
                        cx.notify();
                    }
                    panel.pump(cx);
                });
            })
            .detach();
        }
    }

    fn masked(&self) -> bool {
        self.stamp.is_none_or(|stamp| stamp.masked)
    }

    fn perform(
        &mut self,
        action: Action,
        generation: u64,
        index: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active()
            || self.view_generation != generation
            || self.pick.is_some()
            || self.selection.sole() != Some(index)
            || self.menu.is_some()
            || !self.visible.contains(&index)
            || !self.current(cx)
            || self.pending.is_some()
            || self.search.read(cx).is_composing()
        {
            return;
        }
        let Some(row) = self.entries.get(index) else {
            return;
        };
        if !row.actions(self.masked()).contains(&action) {
            return;
        }
        self.message = None;
        match &row.origin {
            #[cfg(target_os = "macos")]
            Origin::File(file) => {
                let op = match action {
                    Action::Preview => files::Action::Preview,
                    Action::Convert => files::Action::Convert,
                    Action::SaveMovie => files::Action::SaveMovie,
                    Action::Copy => files::Action::Copy,
                    Action::Pin => files::Action::Pin,
                    Action::Edit => files::Action::Edit,
                    Action::Star => files::Action::Star,
                    _ => return,
                };
                let Some(session) = &self.session else { return };
                match session.submit(|| files::perform(file, op)) {
                    Ok(()) => self.pending = Some(action),
                    Err(error) => self.message = Some(error),
                }
            }
            #[cfg(target_os = "macos")]
            Origin::Pin(pin) => {
                let op = match action {
                    Action::Locate => pins::Action::Locate,
                    Action::Copy => pins::Action::Copy,
                    Action::Duplicate => pins::Action::Duplicate,
                    Action::Restore => pins::Action::Restore,
                    _ => return,
                };
                match pins::perform(pin, op) {
                    Ok(()) if action == Action::Copy => {
                        self.message = Some(tr("已复制", "Copied").into())
                    }
                    Ok(()) => self.tick(cx),
                    Err(error) => self.message = Some(error),
                }
            }
            #[cfg(any(debug_assertions, test))]
            Origin::Sample(_) => self.message = Some(format!("{action:?}")),
        }
        cx.notify();
    }

    fn navigate(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.current(cx) {
            return false;
        }
        if self.pick.is_some() {
            return self.pick_key(key, shift, window, cx);
        }
        if key == "escape" && self.selection.order.len() > 1 {
            self.select(Selection::default(), cx);
            return true;
        }
        if key == "escape" && self.tools_open {
            self.tools_open = false;
            self.view_generation = self.view_generation.wrapping_add(1);
            cx.notify();
            return true;
        }
        if key == "escape" && !self.query.is_empty() {
            self.escape_search(window, cx);
            return true;
        }
        let Some(index) = self.selection.active else {
            if !self.visible.is_empty()
                && matches!(key, "left" | "up" | "right" | "down" | "home" | "end")
            {
                let pos = if matches!(key, "end" | "up" | "left") {
                    self.visible.len() - 1
                } else {
                    0
                };
                self.choose(self.visible[pos], false, false, cx);
                self.keep_selection();
                return true;
            }
            return false;
        };
        let Some(pos) = self.visible.iter().position(|i| *i == index) else {
            return false;
        };
        let count = self.visible.len();
        let columns = self.columns();
        let next = match key {
            "left" => pos.saturating_sub(1),
            "right" => (pos + 1).min(count - 1),
            "up" => pos.saturating_sub(columns),
            "down" => (pos + columns).min(count - 1),
            "home" => 0,
            "end" => count - 1,
            "enter" | "space" => {
                let action = self.entries[index].actions(self.masked())[0];
                self.perform(action, self.view_generation, index, window, cx);
                return true;
            }
            _ => return false,
        };
        self.choose(self.visible[next], false, shift, cx);
        self.scroll
            .scroll_to_item(next / columns, ScrollStrategy::Center);
        cx.notify();
        true
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn cancel_clipboard_pending() {
    session::cancel_clipboard();
}

pub(crate) struct Workspace(Entity<Panel>);

impl Panel {
    fn retire(&mut self, cx: &mut App) {
        self.poll = None;
        self.page = None;
        self.host = None;
        self.reset(cx);
        self.session = None;
    }

    fn mount(&mut self, page: Page, host: Arc<HostState>, cx: &mut Context<Self>) {
        self.retire(cx);
        self.page = Some(page);
        self.search_style = None;
        #[cfg(any(debug_assertions, test))]
        if self.fixture {
            self.reload(cx);
            return;
        }
        self.host = Some(host);
        self.session = Some(session::Session::new(page == Page::Clipboard));
        self.reload(cx);
        self.poll = Some(cx.spawn(async move |this, cx| loop {
            Timer::after(Duration::from_millis(280)).await;
            if this.update(cx, |panel, cx| panel.tick(cx)).is_err() {
                break;
            }
        }));
    }
}

impl Workspace {
    pub(crate) fn new(window: &mut Window, cx: &mut App) -> Self {
        Self(cx.new(|cx| Panel::new(window, cx)))
    }

    pub(super) fn activate(&self, host: Arc<HostState>, cx: &mut App) {
        self.0
            .update(cx, |panel, cx| panel.mount(Page::Clipboard, host, cx));
    }

    pub(crate) fn suspend(&self, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |panel, cx| {
            if panel.page.is_none() {
                return;
            }
            panel.retire(cx);
            panel.search.update(cx, |input, cx| {
                input.set_text(panel.query.clone(), window, cx)
            });
            cx.notify();
        });
    }

    pub(crate) fn can_leave(&self, cx: &App) -> bool {
        !self.0.read(cx).search.read(cx).is_composing()
    }

    pub(crate) fn is_overlay_open(&self, cx: &App) -> bool {
        self.0.read(cx).menu.is_some() || !self.can_leave(cx)
    }

    pub(super) fn blocks_fold(&self, window: &Window, cx: &App) -> bool {
        let panel = self.0.read(cx);
        panel.pending.is_some()
            || panel.menu.is_some()
            || panel.pick.is_some()
            || panel.search.read(cx).blocks_auto_fold(window)
    }

    pub(super) fn search_focused(&self, window: &Window, cx: &App) -> bool {
        self.0
            .read(cx)
            .search
            .read(cx)
            .focus_handle()
            .is_focused(window)
    }

    pub(super) fn focus_gallery(&self, window: &mut Window, cx: &App) {
        self.0.read(cx).focus.focus(window);
    }

    pub(super) fn focus_gallery_search(&self, window: &mut Window, cx: &App) {
        self.0.read(cx).search.read(cx).focus_handle().focus(window);
    }

    pub(super) fn gallery_search(&self, cx: &App) -> gpui::AnyElement {
        self.0.read(cx).search.clone().into_any_element()
    }

    pub(super) fn set_clipboard_gallery_range(&self, range: Dates, cx: &mut App) {
        self.0.update(cx, |panel, cx| {
            if panel.range != range {
                panel.range = range;
                panel.filter(None, cx);
            }
        });
    }

    pub(super) fn panel(
        &self,
        tokens: DesignTokens,
        dark: bool,
        width: f32,
        _: &mut Window,
        cx: &mut App,
    ) -> Entity<Panel> {
        self.0.update(cx, |panel, cx| {
            let before = panel.columns();
            panel.width = width;
            panel.dark = dark;
            panel.tokens = Some(tokens);
            let tokens = panel.tokens.as_ref().unwrap();
            let t = tokens.theme(dark);
            let style = (
                dark,
                cliphost_core::i18n::is_english(),
                t.text.clone(),
                t.text_muted.clone(),
                t.tab_active.clone(),
                t.accent.clone(),
                tokens.layout.search_height,
                tokens.typography.category_font_size,
            );
            if panel.search_style.as_ref() != Some(&style) {
                panel.search_style = Some(style);
                let placeholder = if panel.page == Some(Page::Settings { pins: true }) {
                    tr("搜索贴图", "Search pins")
                } else {
                    tr("搜索图库", "Search gallery")
                };
                panel.search.update(cx, |input, cx| {
                    input.set_colors(
                        InputColors {
                            background: gpui::transparent_black(),
                            foreground: color(&t.text),
                            placeholder: color(&t.text_muted).opacity(0.6),
                            border: gpui::transparent_black(),
                            selection: color(&t.tab_active),
                            caret: color(&t.accent),
                        },
                        cx,
                    );
                    input.set_metrics(
                        tokens.layout.search_height - 2.,
                        tokens.typography.category_font_size,
                        0.,
                        cx,
                    );
                    input.set_placeholder(placeholder, cx);
                });
            }
            if before != panel.columns() {
                panel.keep_selection();
            }
            if panel.stamp != panel.stamp_now(cx) {
                panel.reload(cx);
            }
        });
        self.0.clone()
    }

    #[cfg(debug_assertions)]
    pub(super) fn gallery_diagnostics(&self, cx: &App) -> (usize, bool, usize) {
        let panel = self.0.read(cx);
        (
            panel.visible.len(),
            panel.list,
            panel.cache.values().flatten().count(),
        )
    }
}

#[cfg(target_os = "macos")]
impl ClipboardPreview {
    pub(super) fn macos_gallery_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(workspace) = self.gallery.workspace.as_ref() else {
            return false;
        };
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if workspace.0.read(cx).menu.is_some() {
            // The active menu owns Escape and navigation, including during dismissal.
            return true;
        }
        if !workspace.can_leave(cx) {
            return key == "tab";
        }
        if modifiers.platform && modifiers.number_of_modifiers() == 1 && key == "f" {
            self.focus_search(window, cx);
            return true;
        }
        if !workspace.0.read(cx).focus.is_focused(window) {
            return false;
        }
        let handled = workspace.grid_key(event, window, cx);
        if !handled && !modifiers.modified() && key == "escape" {
            self.set_clipboard_route("/clipboard", window, cx);
            return true;
        }
        handled
    }
}

#[cfg(target_os = "macos")]
impl Workspace {
    fn grid_key(&self, event: &KeyDownEvent, window: &mut Window, cx: &mut App) -> bool {
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if modifiers.platform && modifiers.number_of_modifiers() == 1 && key == "a" {
            if !event.is_held {
                self.0
                    .update(cx, |p, cx| p.select_all(p.view_generation, window, cx));
            }
            return true;
        }
        if modifiers.platform && modifiers.number_of_modifiers() == 1 && key == "c" {
            if !event.is_held {
                self.0.update(cx, |p, cx| {
                    if let Some(index) = p.selection.sole() {
                        p.perform(Action::Copy, p.view_generation, index, window, cx);
                    }
                });
            }
            return true;
        }
        let extend = modifiers.shift
            && modifiers.number_of_modifiers() == 1
            && matches!(key, "left" | "right" | "up" | "down" | "home" | "end");
        if modifiers.modified() && !extend {
            return false;
        }
        if key == "backspace" {
            let field = self.0.read(cx).search.clone();
            field.update(cx, |input, cx| input.list_search_backspace(cx));
            return true;
        }
        if event.is_held && matches!(key, "enter" | "space" | "escape") {
            return true;
        }
        self.0
            .update(cx, |p, cx| p.navigate(key, extend, window, cx))
    }
}
