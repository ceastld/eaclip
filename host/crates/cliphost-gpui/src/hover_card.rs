//! GPUI hover card (2026-10-24). Mixed QQ text/images show as one card; file
//! items show a file list with a cascade preview (images and bounded text or
//! code). List previews stay outside the window, centered at the pointer's
//! height. Menu previews align with the top of their row beside the menu.
//! Neither takes focus. Both follow the hover ledger's tickets and leave grace.
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use cliphost_core::{i18n::tr, HostState};
use gpui::{
    canvas, div, img, prelude::*, px, relative, AnimationExt, AnyElement, App, Context,
    HighlightStyle, MouseButton, ScrollHandle, SharedString, StyledText, Task, Timer, Window,
    WindowHandle, WindowOptions,
};
use serde_json::json;

use crate::{
    crisp_svg::svg,
    hover::{
        placement::{CenterMotion, CursorAnchor},
        CardAdmission, CardCommand, CardTracker, Content, FileCard, RichCard, RichPart,
    },
    motion,
    native_content::{self, ContentImage, ContentImageHolderLease},
    platform,
    preview::DesignTokens,
    text_preview::{self, TextPreview, Token},
    view::color,
};

const MARGIN: f32 = 10.0;
const GAP: f32 = 8.0;
const CASCADE_GAP: f32 = 6.0;
const RICH_WIDTH: f32 = 380.0;
const FILES_WIDTH: f32 = 300.0;
const TEXT_CARD_WIDTH: f32 = 480.0;
const PREVIEW_WIDTH: f32 = 340.0;
const TEXT_PREVIEW_WIDTH: f32 = 460.0;
const MAX_HEIGHT: f32 = 460.0;
const FILES_HEAD: f32 = 36.0;
const FILE_ROW: f32 = 40.0;
const VISIBLE_ROWS: usize = 10;
const LEAVE_GRACE: Duration = Duration::from_millis(180);
/// Same session side rule as the native image preview (2026-10-24).
const COMFORT: f32 = 480.0;
/// Keep menu file cascades open while moving across neighboring menu rows.
const AIM_HOLD: Duration = Duration::from_millis(140);
const FIRST_FILE_HOVER: Duration = Duration::from_millis(120);
const GLIDE_STEPS: u32 = 8;
const CACHE_LIMIT: usize = 48;

type Rect = (f32, f32, f32, f32);

#[cfg(all(windows, debug_assertions))]
#[path = "hover_card_fixture.rs"]
pub mod fixture;

#[derive(Clone)]
enum Slot<T> {
    Loading,
    Ready(T),
    Failed(String),
}

struct CardImage {
    bitmap: ContentImage,
    _lease: ContentImageHolderLease,
}

impl From<ContentImage> for CardImage {
    fn from(bitmap: ContentImage) -> Self {
        let lease = ContentImageHolderLease::new(vec![bitmap.image.clone()]);
        Self { bitmap, _lease: lease }
    }
}

impl CardImage {
    fn render(&self, style: impl FnOnce(gpui::Img) -> gpui::Img) -> AnyElement {
        let child = style(img(self.bitmap.source())).into_any_element();
        native_content::render_content_image(&self.bitmap, child)
    }
}

#[derive(Default)]
struct CardCache {
    // Warm switches can share in-flight loads. Only a real hide ends the
    // cache lifetime, independently of the per-card animation epoch.
    generation: u64,
    images: HashMap<String, Slot<CardImage>>,
    texts: HashMap<String, Slot<TextPreview>>,
    sizes: HashMap<String, Option<u64>>,
}

impl CardCache {
    fn retire(&mut self) {
        *self = Self { generation: self.generation.wrapping_add(1), ..Self::default() };
    }

    fn for_load(&mut self, generation: u64) -> Option<&mut Self> {
        (self.generation == generation).then_some(self)
    }
}

#[derive(Clone, Copy, Debug)]
enum CardAnchor {
    Cursor(CursorAnchor),
    Menu { top: i32, work: (i32, i32, i32, i32), scale: f64 },
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CardLayout {
    /// The card is right of its anchor.
    pub right: bool,
    /// Physical screen rectangle of the popup window.
    pub window: (i32, i32, i32, i32),
    /// Logical offsets inside the window.
    pub card_x: f32,
    pub card_width: f32,
    pub preview_x: f32,
    pub preview_width: f32,
    pub height: f32,
    anchor: CardAnchor,
    /// Physical pixels per logical pixel on the card's monitor.
    pub scale: f32,
}

impl CardLayout {
    /// Distance from the top of the transparent window to the target line.
    fn anchor_y(self) -> f32 {
        let y = match self.anchor {
            CardAnchor::Cursor(cursor) => cursor.y,
            CardAnchor::Menu { top, .. } => top,
        };
        ((y - self.window.1) as f32 / self.scale).clamp(MARGIN, MARGIN + self.height)
    }

    fn center_column(self) -> (bool, f32) {
        let above = self.anchor_y() - MARGIN;
        let below = self.height - above;
        (above <= below, 2.0 * above.min(below).max(0.0))
    }

    fn set_center(&mut self, next: CursorAnchor) {
        self.window.1 = next.center_top(self.window.3);
        self.anchor = CardAnchor::Cursor(next);
    }

    /// The new width and side are effective immediately, so even a growing
    /// left card never sweeps over its owner. Only the center can animate.
    fn start_motion(&mut self, previous: Option<(bool, i32)>, now: Instant) -> Option<CenterMotion> {
        let CardAnchor::Cursor(cursor) = self.anchor else { return None; };
        let (right, y) = previous?;
        if right != self.right || !(cursor.work.1..cursor.work.3).contains(&y) {
            return None;
        }
        let motion = CenterMotion::new(y, cursor.y, now)?;
        self.set_center(CursorAnchor { y, ..cursor });
        Some(motion)
    }

    fn track(
        &mut self,
        row: [i32; 4],
        point: (i32, i32),
        motion: &mut Option<CenterMotion>,
        now: Instant,
    ) -> bool {
        let CardAnchor::Cursor(cursor) = self.anchor else { return false; };
        let Some(mut next) = cursor.tracking(row, point) else {
            *motion = None;
            return false;
        };
        next.y = CenterMotion::step(motion, next.y, now);
        if next.y == cursor.y {
            return false;
        }
        self.set_center(next);
        true
    }

    fn can_glide_to(&self, next: &Self) -> bool {
        // glide_to resizes at the old origin before moving. Growing a left
        // card there would briefly put its right edge over the source list.
        self.right == next.right && (self.right || next.window.2 <= self.window.2)
    }
}

/// Fit the cascade in the remaining width of the chosen side.
fn column_widths(room: f32, card: f32, preview: f32) -> (f32, f32) {
    let preview = preview.min(room - 2.0 * MARGIN - card - CASCADE_GAP);
    let preview = if preview < 160.0 { 0.0 } else { preview };
    let extra = if preview > 0.0 { CASCADE_GAP + preview } else { 0.0 };
    (preview, 2.0 * MARGIN + card + extra)
}

/// Keep the interactive list nearest the pointer, with the preview outside it.
fn column_offsets(right: bool, card: f32, preview: f32) -> (f32, f32) {
    if right {
        (MARGIN, MARGIN + card + CASCADE_GAP)
    } else if preview > 0.0 {
        (MARGIN + preview + CASCADE_GAP, MARGIN)
    } else {
        (MARGIN, MARGIN)
    }
}

fn card_placement(
    owner: isize,
    anchor: [i32; 4],
    beside: Option<[i32; 4]>,
    card_width: f32,
    preview_width: f32,
    preferred_right: Option<bool>,
) -> Option<CardLayout> {
    let (edges, target) = if let Some([left, _, right, _]) = beside {
        let area = cliphost_core::window_place::overlay_work_area_from_point(anchor[0], anchor[1])?;
        let w = area.work;
        let work = (w.left as i32, w.top as i32, w.right() as i32, w.bottom() as i32);
        ((left, right), CardAnchor::Menu { top: anchor[1], work, scale: area.dpi_scale_y })
    } else {
        let bounds = cliphost_core::window_place::window_screen_rect(owner)?;
        ((bounds.left as i32, bounds.right() as i32), CardAnchor::Cursor(CursorAnchor::sample(anchor)?))
    };
    layout_beside(edges, target, card_width, preview_width, preferred_right)
}

/// The whole list window (or the painted menu columns) is off limits.
fn layout_beside(
    (owner_left, owner_right): (i32, i32),
    anchor: CardAnchor,
    card_width: f32,
    preview_width: f32,
    preferred_right: Option<bool>,
) -> Option<CardLayout> {
    let (work, s, gap, min_width) = match anchor {
        CardAnchor::Cursor(c) => (c.work, c.scale as f32, c.gap, 160.0),
        CardAnchor::Menu { work, scale, .. } =>
            (work, scale as f32, (GAP * scale as f32).round() as i32, 240.0),
    };
    let (work_left, work_top, work_right, work_bottom) = work;
    let right_room = (work_right - owner_right - gap) as f32 / s;
    let left_room = (owner_left - gap - work_left) as f32 / s;
    // Flip before shrinking the main card. The optional cascade yields first.
    let card_width = card_width.min(right_room.max(left_room) - MARGIN);
    let height = MAX_HEIGHT.min((work_bottom - work_top) as f32 / s - 2.0 * MARGIN);
    if card_width < min_width || height < FILES_HEAD + FILE_ROW + 32.0 {
        return None;
    }
    let mut right = preferred_right.unwrap_or(right_room >= COMFORT || right_room >= left_room);
    let fits = |room: f32| room >= card_width + MARGIN;
    if !fits(if right { right_room } else { left_room }) && fits(if right { left_room } else { right_room }) {
        right = !right;
    }
    let room = if right { right_room } else { left_room };
    if !fits(room) {
        return None;
    }
    let (preview_width, width) = column_widths(room + MARGIN, card_width, preview_width);
    let (card_x, preview_x) = column_offsets(right, card_width, preview_width);
    let physical_width = (width * s).round() as i32;
    let physical_height = ((height + 2.0 * MARGIN) * s).round() as i32;
    let margin = (MARGIN * s).round() as i32;
    let x = if right {
        owner_right + gap - margin
    } else {
        owner_left - gap + margin - physical_width
    };
    let y = match anchor {
        CardAnchor::Cursor(c) => c.center_top(physical_height),
        CardAnchor::Menu { top, .. } => (top - margin).clamp(work_top, (work_bottom - physical_height).max(work_top)),
    };
    Some(CardLayout {
        right,
        window: (x, y, physical_width, physical_height),
        card_x,
        card_width,
        preview_x,
        preview_width,
        height,
        anchor,
        scale: s,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pointer {
    /// The ledger owns visibility; a row leave starts the grace.
    Anchored,
    Leaving(Instant),
    /// The pointer is inside the card or its preview.
    Inside,
}

struct PendingShow {
    command: CardCommand,
    at: Instant,
}

pub struct HoverCard {
    admission: Option<CardAdmission>,
    tracker: Option<CardTracker>,
    host: HostState,
    tokens: DesignTokens,
    dark: bool,
    owner: isize,
    ticket: u64,
    epoch: u64,
    content: Option<Content>,
    layout: Option<CardLayout>,
    list_anchor: Option<[i32; 4]>,
    preferred_right: Option<bool>,
    visible: bool,
    pointer: Pointer,
    pending: Option<PendingShow>,
    focus: Option<usize>,
    focus_task: Option<Task<()>>,
    cache: CardCache,
    rich_scroll: ScrollHandle,
    list_scroll: ScrollHandle,
    text_scroll: ScrollHandle,
    row_tops: Rc<RefCell<HashMap<usize, f32>>>,
    regions: Rc<RefCell<HashMap<usize, Rect>>>,
    last_regions: Rc<RefCell<Vec<Rect>>>,
    watch: Option<Task<()>>,
    glide: Option<Task<()>>,
    center_motion: Option<CenterMotion>,
    frame_queued: bool,
    publish_pending: bool,
    fade_in: bool,
    /// Fixture captures paint a desktop-like backdrop behind the cards.
    backdrop: bool,
}

/// Wire the hover service to one lazily created card window.
#[cfg(windows)]
pub fn install(service: &crate::service::NativeHost, tokens: DesignTokens, cx: &mut App) {
    let Ok(hover) = service.hover_service() else {
        return;
    };
    let host = service.state();
    install_service(hover, host, tokens, cx);
}

#[cfg(windows)]
pub(crate) fn install_service(
    hover: Arc<crate::hover::HoverService>,
    host: Arc<HostState>,
    tokens: DesignTokens,
    cx: &mut App,
) {
    let admission = hover.card_admission();
    let tracker = hover.card_tracker();
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel::<CardCommand>();
    hover.set_card_sink(Some(Arc::new(move |command| {
        let _ = sender.send(command);
    })));
    cx.spawn(async move |cx| {
        let mut card: Option<WindowHandle<HoverCard>> = None;
        while let Some(command) = receiver.recv().await {
            if matches!(command, CardCommand::Track) {
                tracker.ack_move();
            }
            let result = cx.update(|cx| {
                HoverCard::dispatch(&mut card, &host, &tokens, &admission, &tracker, command, cx)
            });
            if result.is_err() {
                break;
            }
        }
    })
    .detach();
}

impl HoverCard {
    fn dispatch(
        card: &mut Option<WindowHandle<Self>>,
        host: &HostState,
        tokens: &DesignTokens,
        admission: &CardAdmission,
        tracker: &CardTracker,
        command: CardCommand,
        cx: &mut App,
    ) {
        if let CardCommand::Show { owner, ticket, .. } = &command {
            if !admission(*owner, *ticket) {
                return;
            }
        }
        if card.is_none() {
            if !matches!(command, CardCommand::Show { .. }) {
                return;
            }
            native_content::ensure_image_retirement_scheduler(cx);
            let (host, tokens) = (host.clone(), tokens.clone());
            match cx.open_window(
                WindowOptions {
                    titlebar: None,
                    focus: false,
                    show: false,
                    is_resizable: false,
                    is_minimizable: false,
                    window_background: gpui::WindowBackgroundAppearance::Transparent,
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title(tr("EaClip · 悬浮预览", "EaClip · Hover preview"));
                    cx.new(|_| {
                        let mut card = Self::new(host, tokens);
                        card.admission = Some(admission.clone());
                        card.tracker = Some(tracker.clone());
                        card
                    })
                },
            ) {
                Ok(handle) => *card = Some(handle),
                Err(error) => {
                    tracing::debug!(%error, "Hover card window unavailable");
                    return;
                }
            }
        }
        let Some(handle) = *card else { return };
        if handle
            .update(cx, |this, window, cx| {
                this.apply(command, window, cx);
            })
            .is_err()
        {
            *card = None;
        }
    }

    fn new(host: HostState, tokens: DesignTokens) -> Self {
        Self {
            admission: None,
            tracker: None,
            host,
            tokens,
            dark: false,
            owner: 0,
            ticket: 0,
            epoch: 0,
            content: None,
            layout: None,
            list_anchor: None,
            preferred_right: None,
            visible: false,
            pointer: Pointer::Anchored,
            pending: None,
            focus: None,
            focus_task: None,
            cache: CardCache::default(),
            rich_scroll: ScrollHandle::new(),
            list_scroll: ScrollHandle::new(),
            text_scroll: ScrollHandle::new(),
            row_tops: Rc::default(),
            regions: Rc::default(),
            last_regions: Rc::default(),
            watch: None,
            glide: None,
            center_motion: None,
            frame_queued: false,
            publish_pending: false,
            fade_in: true,
            backdrop: false,
        }
    }

    fn apply(&mut self, command: CardCommand, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            CardCommand::Track => {
                if let Some(point) = platform::cursor_position() {
                    self.track_point(point, window, cx);
                }
            }
            CardCommand::Hide { owner, ticket, force } => {
                if ticket < self.ticket || (owner != self.owner && self.owner != 0) {
                    return;
                }
                self.ticket = ticket;
                self.pending = None;
                self.publish_pending = false;
                self.center_motion = None;
                if !self.visible {
                    return;
                }
                if force {
                    self.hide(window, cx);
                } else if self.pointer == Pointer::Anchored {
                    self.pointer = Pointer::Leaving(Instant::now());
                }
            }
            CardCommand::Show { ticket, .. } if ticket < self.ticket => {}
            CardCommand::Show { ref content, warm, ticket, owner, anchor, beside, .. } => {
                // The owner already delays diagonal crossings in a list.
                // Keep the interactive menu's aim grace independent of that.
                let hold = beside.is_some() && self.list_anchor.is_none() && self.visible && warm
                    && owner == self.owner && !self.same_item(content, anchor)
                    && matches!(&self.content, Some(Content::Files(card)) if card.entries().count() > 1);
                if hold {
                    self.ticket = ticket;
                    self.pending = Some(PendingShow { command, at: Instant::now() + AIM_HOLD });
                    return;
                }
                self.show(command, window, cx);
            }
        }
    }

    /// File chips in one row share a card. Identical content in another row
    /// must still open at the new pointer location.
    fn same_item(&self, content: &Content, anchor: [i32; 4]) -> bool {
        if self.list_anchor.is_some_and(|row| row != anchor) {
            return false;
        }
        match (&self.content, content) {
            (Some(Content::Files(old)), Content::Files(new)) => old.paths == new.paths,
            (Some(old), new) => old == new,
            _ => false,
        }
    }

    fn show(&mut self, command: CardCommand, window: &mut Window, cx: &mut Context<Self>) {
        let CardCommand::Show {
            owner, ticket, anchor, beside, preferred_right, dark, warm, content, ..
        } = command else {
            return;
        };
        // Also runs when an interactive card's AIM_HOLD completes. The worker
        // admission check predates both the UI queue and this optional delay.
        if self.admission.as_ref().is_some_and(|admit| !admit(owner, ticket)) {
            return;
        }
        self.ticket = ticket;
        self.pending = None;
        if !window_visible(owner) {
            self.hide(window, cx);
            return;
        }
        let active_list = beside.is_none() && self.list_anchor.is_some() && self.visible && owner == self.owner;
        let previous_center = if beside.is_none() {
            self.tracker.as_ref().and_then(|tracker| tracker.previous(owner)).or_else(|| {
                if active_list { self.list_position() } else { None }
            })
        } else {
            None
        };
        if active_list && self.preferred_right == preferred_right && self.same_item(&content, anchor) {
            self.pointer = Pointer::Anchored;
            if let Content::Files(card) = &content {
                if card.focus.is_some() {
                    self.set_focus(card.focus, Duration::ZERO, cx);
                }
            }
            self.publish_pending = true;
            self.request_tracking_frame(window, cx);
            cx.notify();
            return;
        }
        let (card_width, preview_width) = match &content {
            Content::Rich(_) => (RICH_WIDTH, 0.0),
            Content::Files(card) if card.entries().count() == 1 && card.focus.is_some() => (TEXT_CARD_WIDTH, 0.0),
            Content::Files(card) if card.entries().count() == 1 => (FILES_WIDTH, 0.0),
            Content::Files(card) => (
                FILES_WIDTH,
                if card.entries().any(|(_, path)| crate::hover::content::local_text_path(path)) {
                    TEXT_PREVIEW_WIDTH
                } else {
                    PREVIEW_WIDTH
                },
            ),
            _ => return,
        };
        let previous_menu = self.layout.filter(|_| beside.is_some() && self.list_anchor.is_none()
            && self.visible && warm && owner == self.owner);
        let side = preferred_right.or(previous_center.map(|p| p.0)).or(previous_menu.map(|old| old.right));
        let Some(mut layout) = card_placement(
            owner, anchor, beside, card_width, preview_width, side,
        ) else {
            // A fast sweep can leave the row after admission but before
            // placement. Keep the last card for the ordinary leave grace.
            let [l, t, r, b] = anchor;
            if active_list && platform::cursor_position().is_some_and(|(x, y)| {
                !(l..r).contains(&x) || !(t..b).contains(&y)
            }) {
                self.publish_pending = false;
                self.center_motion = None;
                if self.pointer == Pointer::Anchored {
                    self.pointer = Pointer::Leaving(Instant::now());
                }
                return;
            }
            self.hide(window, cx);
            return;
        };
        if self.list_anchor.is_some() && (owner != self.owner || beside.is_some()) {
            if let Some(tracker) = &self.tracker {
                tracker.hidden(self.owner);
            }
        }
        let animate = !motion::reduced_motion();
        self.center_motion = layout.start_motion(previous_center.filter(|_| animate), Instant::now());
        self.publish_pending = beside.is_none();
        self.fade_in = animate && (beside.is_some() || (!warm && previous_center.is_none()));
        self.pointer = Pointer::Anchored;
        self.owner = owner;
        self.dark = dark;
        self.epoch += 1;
        self.layout = Some(layout);
        self.list_anchor = beside.is_none().then_some(anchor);
        self.preferred_right = preferred_right;
        self.focus = None;
        self.focus_task = None;
        self.rich_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
        self.list_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
        self.text_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
        self.row_tops.borrow_mut().clear();
        self.regions.borrow_mut().clear();
        self.last_regions.borrow_mut().clear();
        if let Content::Files(card) = &content {
            self.focus = card.focus;
            if beside.is_some() {
                for (_, path) in card.entries() {
                    self.cache.texts.remove(path);
                    self.cache.sizes.remove(path);
                }
            }
        }
        self.content = Some(content);
        self.load(cx);
        self.visible = true;
        cx.notify();
        if let Some(from) = previous_menu.filter(|old| old.can_glide_to(&layout)).map(|old| old.window) {
            if from != layout.window && animate {
                self.glide_to(from, layout.window, owner, window, cx);
                self.watch(window, cx);
                return;
            }
        }
        self.glide = None;
        if platform::overlay_show(window, owner, layout.window).is_err() {
            self.hide(window, cx);
            return;
        }
        // The main region probe schedules publication after the first paint.
        self.watch(window, cx);
    }

    fn list_position(&self) -> Option<(bool, i32)> {
        let layout = self.layout?;
        let CardAnchor::Cursor(cursor) = layout.anchor else { return None; };
        // The first probe covers the main card (or the single text preview).
        // Its symmetric hit padding leaves the measured center unchanged.
        let y = self.last_regions.borrow().first().map_or(cursor.y, |&(_, top, _, h)| {
            layout.window.1 + ((top + h * 0.5) * layout.scale).round() as i32
        });
        Some((layout.right, y))
    }

    fn report_move(&self) {
        if self.visible && !self.publish_pending {
            if let (Some(tracker), Some((right, y))) = (&self.tracker, self.list_position()) {
                tracker.moved(self.owner, right, y);
            }
        }
    }

    /// Keep one frame in flight and read live state on delivery. A retarget
    /// never replays a previous ticket's coordinates or hides its successor.
    fn request_tracking_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.frame_queued {
            return;
        }
        self.frame_queued = true;
        cx.on_next_frame(window, |this, window, cx| {
            this.frame_queued = false;
            if !this.visible || this.list_anchor.is_none() || this.last_regions.borrow().is_empty() {
                return;
            }
            // overlay_show and moves are posted to the HWND thread. Wait for
            // the show to finish before retiring a previous native preview.
            if platform::has_pending(window).unwrap_or(false) {
                this.request_tracking_frame(window, cx);
                return;
            }
            if this.publish_pending {
                if platform::take_error(window).ok().flatten().is_some() {
                    this.hide(window, cx);
                    return;
                }
                this.publish_pending = false;
                if let (Some(tracker), Some((right, y))) = (&this.tracker, this.list_position()) {
                    tracker.shown(this.owner, this.ticket, right, y);
                }
            }
            if let Some(point) = platform::cursor_position() {
                this.track_point(point, window, cx);
            }
        });
    }

    fn track_point(&mut self, point: (i32, i32), window: &mut Window, cx: &mut Context<Self>) {
        if !self.visible || self.publish_pending || self.frame_queued
            || self.pointer != Pointer::Anchored || self.pending.is_some()
        {
            return;
        }
        let (Some(row), Some(mut layout)) = (self.list_anchor, self.layout) else { return; };
        let old_y = layout.window.1;
        let old_anchor = layout.anchor_y();
        if layout.track(row, point, &mut self.center_motion, Instant::now()) {
            // A horizontal move takes no HWND calls. Under load discard
            // intermediate samples and pick up the latest point next frame.
            if platform::has_pending(window).unwrap_or(false) {
                self.request_tracking_frame(window, cx);
                return;
            }
            let (x, y, _, _) = layout.window;
            if old_y != y && platform::set_geometry(window, Some((x, y)), None).is_err() {
                return;
            }
            self.layout = Some(layout);
            if old_y != y {
                self.report_move();
            }
            // At a work-area edge a short card moves inside the clamped HWND.
            // Otherwise moving the HWND alone needs no GPUI layout or paint.
            if layout.anchor_y() != old_anchor {
                cx.notify();
            }
        }
        if self.center_motion.is_some() {
            self.request_tracking_frame(window, cx);
        }
    }

    fn glide_to(
        &mut self,
        from: (i32, i32, i32, i32),
        to: (i32, i32, i32, i32),
        owner: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let epoch = self.epoch;
        let _ = platform::overlay_show(window, owner, (from.0, from.1, to.2, to.3));
        self.glide = Some(cx.spawn_in(window, async move |this, cx| {
            for step in 1..=GLIDE_STEPS {
                Timer::after(Duration::from_millis(16)).await;
                let t = step as f32 / GLIDE_STEPS as f32;
                let eased = 1.0 - (1.0 - t).powi(3);
                let x = from.0 + ((to.0 - from.0) as f32 * eased).round() as i32;
                let y = from.1 + ((to.1 - from.1) as f32 * eased).round() as i32;
                let alive = this.update_in(cx, |this, window, _| {
                    if this.epoch != epoch || !this.visible {
                        return false;
                    }
                    let _ = platform::set_geometry(window, Some((x, y)), None);
                    true
                });
                if !matches!(alive, Ok(true)) {
                    return;
                }
            }
        }));
    }

    fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tracker) = &self.tracker {
            tracker.hidden(self.owner);
        }
        self.publish_pending = false;
        self.center_motion = None;
        self.visible = false;
        self.pending = None;
        self.content = None;
        self.cache.retire();
        self.focus = None;
        self.focus_task = None;
        self.watch = None;
        self.glide = None;
        self.pointer = Pointer::Anchored;
        let _ = platform::hide(window);
        cx.notify();
    }

    /// Leave grace, pointer-inside tracking, owner visibility and the
    /// delayed aim switch. Runs only while the card is visible.
    fn watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.watch.is_some() {
            return;
        }
        self.watch = Some(cx.spawn_in(window, async move |this, cx| loop {
            Timer::after(Duration::from_millis(40)).await;
            let keep = this.update_in(cx, |this, window, cx| {
                if !this.visible {
                    this.watch = None;
                    return false;
                }
                if !window_visible(this.owner) {
                    this.hide(window, cx);
                    return false;
                }
                let point = platform::cursor_position();
                let inside = point.is_some_and(|point| this.cursor_inside(point));
                this.pointer = match (this.pointer, inside) {
                    (_, true) => Pointer::Inside,
                    (Pointer::Inside, false) => Pointer::Leaving(Instant::now()),
                    (pointer, false) => pointer,
                };
                if inside {
                    this.pending = None;
                } else if let Some(point) = point {
                    this.track_point(point, window, cx);
                }
                if let Some(pending) = this.pending.take() {
                    if Instant::now() >= pending.at {
                        this.show(pending.command, window, cx);
                    } else {
                        this.pending = Some(pending);
                    }
                }
                if matches!(this.pointer, Pointer::Leaving(since) if since.elapsed() >= LEAVE_GRACE) {
                    this.hide(window, cx);
                    return false;
                }
                true
            });
            if !matches!(keep, Ok(true)) {
                return;
            }
        }));
    }

    fn cursor_inside(&self, (x, y): (i32, i32)) -> bool {
        let Some(layout) = self.layout else {
            return false;
        };
        let scale = layout.scale;
        self.last_regions.borrow().iter().any(|(left, top, width, height)| {
            let left = layout.window.0 as f32 + left * scale;
            let top = layout.window.1 as f32 + top * scale;
            (x as f32) >= left && (x as f32) < left + width * scale && (y as f32) >= top && (y as f32) < top + height * scale
        })
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let mut images = Vec::new();
        let mut sizes = Vec::new();
        match &self.content {
            Some(Content::Rich(card)) => {
                images.extend(card.parts.iter().filter_map(|part| match part {
                    RichPart::Image(path) => Some(path.clone()),
                    RichPart::Text(_) => None,
                }).take(12));
            }
            Some(Content::Files(card)) => {
                for (index, path) in card.entries().take(200) {
                    sizes.push(path.to_owned());
                    if crate::hover::content::local_raster_path(path) && (index < 24 || card.focus == Some(index)) {
                        images.push(path.to_owned());
                    }
                }
            }
            _ => {}
        }
        if self.cache.images.len() > CACHE_LIMIT {
            self.cache.images.retain(|_, slot| matches!(slot, Slot::Loading));
        }
        if self.cache.texts.len() > CACHE_LIMIT {
            self.cache.texts.clear();
        }
        for path in images {
            self.load_image(path, cx);
        }
        let missing: Vec<_> = sizes.into_iter().filter(|path| !self.cache.sizes.contains_key(path)).collect();
        if !missing.is_empty() {
            let generation = self.cache.generation;
            cx.spawn(async move |this, cx| {
                let measured = cx
                    .background_executor()
                    .spawn(async move {
                        missing
                            .into_iter()
                            .map(|path| {
                                let size = std::fs::metadata(&path).ok().filter(|meta| meta.is_file()).map(|meta| meta.len());
                                (path, size)
                            })
                            .collect::<Vec<_>>()
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let Some(cache) = this.cache.for_load(generation) else { return };
                    cache.sizes.extend(measured);
                    cx.notify();
                });
            })
            .detach();
        }
        if let Some(path) = self.focused_path() {
            self.load_preview(path, cx);
        }
    }

    fn load_image(&mut self, path: String, cx: &mut Context<Self>) {
        if self.cache.images.contains_key(&path) {
            return;
        }
        let generation = self.cache.generation;
        self.cache.images.insert(path.clone(), Slot::Loading);
        cx.spawn(async move |this, cx| {
            let source = path.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let metadata = std::fs::metadata(&source).map_err(|error| error.to_string())?;
                    if metadata.len() > 64 * 1024 * 1024 {
                        return Err("Image too large".to_owned());
                    }
                    let bytes = std::fs::read(&source).map_err(|error| error.to_string())?;
                    native_content::list_image(bytes).ok_or_else(|| "Unsupported image".to_owned())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(cache) = this.cache.for_load(generation) else { return };
                cache.images.insert(path, match loaded {
                    Ok(image) => Slot::Ready(image.into()),
                    Err(error) => Slot::Failed(error),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn load_preview(&mut self, path: String, cx: &mut Context<Self>) {
        if crate::hover::content::local_raster_path(&path) {
            self.load_image(path, cx);
            return;
        }
        if !crate::hover::content::local_text_path(&path) || self.cache.texts.contains_key(&path) {
            return;
        }
        let generation = self.cache.generation;
        self.cache.texts.insert(path.clone(), Slot::Loading);
        cx.spawn(async move |this, cx| {
            let source = PathBuf::from(&path);
            let preview = cx
                .background_executor()
                .spawn(async move { text_preview::read_preview(&source) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(cache) = this.cache.for_load(generation) else { return };
                cache.texts.insert(path, match preview {
                    Ok(preview) => Slot::Ready(preview),
                    Err(error) => Slot::Failed(error),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn focused_path(&self) -> Option<String> {
        let Some(Content::Files(card)) = &self.content else { return None };
        let focus = self.focus.or_else(|| (card.entries().count() == 1).then(|| card.entries().next().unwrap().0))?;
        card.paths.get(focus).map(|path| path.trim().to_owned())
    }

    fn set_focus(&mut self, focus: Option<usize>, delay: Duration, cx: &mut Context<Self>) {
        if delay.is_zero() || self.focus.is_some() {
            self.focus_task = None;
            self.focus = focus;
            self.text_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
            if let Some(path) = self.focused_path() {
                self.load_preview(path, cx);
            }
            cx.notify();
            return;
        }
        let epoch = self.epoch;
        self.focus_task = Some(cx.spawn(async move |this, cx| {
            Timer::after(delay).await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch == epoch {
                    this.set_focus(focus, Duration::ZERO, cx);
                }
            });
        }));
    }

    fn open(&mut self, path: String, reveal: bool, window: &mut Window, cx: &mut Context<Self>) {
        let host = self.host.clone();
        cx.background_executor()
            .spawn(async move {
                let params = json!({ "path": path });
                let result = if reveal { host.shell_reveal(&params) } else { host.shell_open_path(&params) };
                if let Err(error) = result {
                    tracing::warn!(%error, "Hover card file action failed");
                }
            })
            .detach();
        self.hide(window, cx);
    }

    fn icon(&self, key: &str, size: f32, tint: gpui::Hsla) -> Option<crate::crisp_svg::CrispSvg> {
        self.tokens
            .icons
            .get(key)
            .map(|path| svg().path(path.clone()).size(px(size)).flex_none().text_color(tint))
    }

    fn region_probe(&self, index: usize) -> AnyElement {
        let regions = self.regions.clone();
        canvas(
            move |bounds, _, _| {
                regions.borrow_mut().insert(
                    index,
                    (
                        f32::from(bounds.left()) - 6.0,
                        f32::from(bounds.top()) - 6.0,
                        f32::from(bounds.size.width) + 12.0,
                        f32::from(bounds.size.height) + 12.0,
                    ),
                );
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }

    /// Center the measured child in a column extending twice the distance
    /// from the nearest edge to the pointer. A taller child grows the column
    /// away from that edge, so it clamps only once it can no longer center.
    /// This works on the first paint and again as text or images arrive.
    fn anchored(&self, layout: CardLayout, card: gpui::Div) -> AnyElement {
        let column = div()
            .absolute()
            .left(px(layout.card_x))
            .w(px(layout.card_width))
            .flex()
            .flex_col();
        let column = match layout.anchor {
            CardAnchor::Cursor(_) => {
                let (top, min_height) = layout.center_column();
                let column = if top { column.top(px(MARGIN)) } else { column.bottom(px(MARGIN)) };
                column.min_h(px(min_height)).max_h(px(layout.height)).justify_center()
            }
            CardAnchor::Menu { .. } => column
                .top(px(MARGIN))
                .h(px(layout.height))
                .child(div().flex_shrink().min_h_0().h(px(layout.anchor_y() - MARGIN))),
        };
        column.child(card.flex_none()).into_any_element()
    }

    fn surface(&self, width: f32) -> gpui::Div {
        let t = self.tokens.theme(self.dark);
        div()
            .relative()
            .w(px(width))
            .max_h(px(self.layout.map_or(MAX_HEIGHT, |layout| layout.height)))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(8.0))
            .border_1()
            .border_color(color(&t.border))
            .bg(color(&t.surface))
            .text_color(color(&t.text))
            .font_family(self.tokens.typography.font_family.clone())
            .text_size(px(12.5))
            .shadow_lg()
    }

    fn rich_card(&self, card: &RichCard, layout: CardLayout) -> AnyElement {
        let t = self.tokens.theme(self.dark).clone();
        let inner = layout.card_width - 24.0;
        let mut body = div()
            .id("hover-card-rich")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.rich_scroll)
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.0))
            .px(px(12.0))
            .pb(px(10.0));
        for part in &card.parts {
            body = body.child(match part {
                RichPart::Text(text) => div()
                    .flex_none()
                    .line_height(relative(1.6))
                    .child(SharedString::from(text.clone()))
                    .into_any_element(),
                RichPart::Image(path) => self.image_block(path, inner, 200.0),
            });
        }
        let card = self.surface(layout.card_width)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(12.0))
                    .pt(px(10.0))
                    .pb(px(8.0))
                    .text_size(px(11.0))
                    .text_color(color(&t.text_muted))
                    .children(self.icon("image", 14.0, color(&t.text_muted)))
                    .child(format!("{} · {} {}", tr("图文", "Rich"), card.images, tr("张图片", "images"))),
            )
            .child(body)
            .child(self.region_probe(0));
        self.anchored(layout, card)
    }

    fn image_block(&self, path: &str, max_width: f32, max_height: f32) -> AnyElement {
        let t = self.tokens.theme(self.dark);
        match self.cache.images.get(path) {
            Some(Slot::Ready(image)) => {
                let bitmap = &image.bitmap;
                let ratio = (max_width / bitmap.width.max(1.0)).min(max_height / bitmap.height.max(1.0)).min(1.0);
                // Scroll bodies would otherwise shrink the box and letterbox it.
                image.render(|img| img
                    .flex_none()
                    .w(px((bitmap.width * ratio).max(1.0)))
                    .h(px((bitmap.height * ratio).max(1.0)))
                    .object_fit(gpui::ObjectFit::Contain)
                    .rounded(px(4.0)))
            }
            Some(Slot::Failed(_)) => div()
                .text_color(color(&t.text_muted))
                .child(tr("[图片不可用]", "[Image unavailable]"))
                .into_any_element(),
            _ => div()
                .flex_none()
                .w(px(max_width))
                .h(px(max_height.min(96.0)))
                .rounded(px(4.0))
                .bg(color(&t.secondary))
                .into_any_element(),
        }
    }

    fn files_card(&self, card: &FileCard, layout: CardLayout, cx: &mut Context<Self>) -> AnyElement {
        let t = self.tokens.theme(self.dark).clone();
        let entries: Vec<(usize, String)> = card.entries().map(|(index, path)| (index, path.to_owned())).collect();
        let images = entries.iter().filter(|(_, path)| crate::hover::content::local_raster_path(path)).count();
        let mut list = div()
            .id("hover-card-files")
            .min_h_0()
            .max_h(px(FILE_ROW * VISIBLE_ROWS as f32))
            .overflow_y_scroll()
            .track_scroll(&self.list_scroll)
            .flex()
            .flex_col()
            .px(px(4.0));
        let epoch = self.epoch;
        for (index, path) in entries.iter().take(200) {
            let (index, path) = (*index, path.clone());
            let name = file_name(&path);
            let active = self.focus == Some(index);
            let mut meta = self.cache.sizes.get(&path).copied().flatten().map(format_size).unwrap_or_default();
            if entries.len() == 1 {
                // A single file row also shows where it lives.
                let folder = folder_of(&path);
                meta = if meta.is_empty() { folder } else { format!("{meta} · {folder}") };
            }
            let thumb: AnyElement = match self.cache.images.get(&path) {
                Some(Slot::Ready(image)) => image.render(|img| img
                    .w(px(36.0))
                    .h(px(26.0))
                    .object_fit(gpui::ObjectFit::Cover)
                    .rounded(px(3.0))),
                _ => div()
                    .w(px(36.0))
                    .flex()
                    .justify_center()
                    .children(self.icon(file_icon(&path), 16.0, color(&t.text_muted)))
                    .into_any_element(),
            };
            let tops = self.row_tops.clone();
            let (open_path, reveal_path) = (path.clone(), path.clone());
            list = list.child(
                div()
                    .id(SharedString::from(format!("hover-card-file-{index}")))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .h(px(FILE_ROW))
                    .flex_none()
                    .px(px(8.0))
                    .rounded(px(5.0))
                    .when(active, |row| row.bg(color(&t.hover)))
                    .hover(|row| row.bg(color(&t.hover)))
                    .child(
                        canvas(move |bounds, _, _| {
                            tops.borrow_mut().insert(index, f32::from(bounds.top()));
                        }, |_, _, _, _| {})
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .child(thumb)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .flex_1()
                            .child(div().truncate().text_size(px(12.0)).child(name))
                            .child(div().truncate().text_size(px(10.5)).text_color(color(&t.text_muted)).child(meta)),
                    )
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered && this.epoch == epoch {
                            this.set_focus(Some(index), FIRST_FILE_HOVER, cx);
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open(open_path.clone(), false, window, cx);
                    }))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open(reveal_path.clone(), true, window, cx);
                    })),
            );
        }
        let card = self.surface(layout.card_width)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .h(px(FILES_HEAD))
                    .px(px(12.0))
                    .pt(px(10.0))
                    .child(div().text_size(px(12.0)).font_weight(gpui::FontWeight::SEMIBOLD).child(format!(
                        "{} {}",
                        entries.len(),
                        tr("个文件", "files")
                    )))
                    .child(div().text_size(px(11.0)).text_color(color(&t.text_muted)).child(if images > 0 {
                        format!("{images} {}", tr("张图片", "images"))
                    } else {
                        String::new()
                    })),
            )
            .child(list)
            .child(
                div()
                    .mt(px(4.0))
                    .px(px(12.0))
                    .py(px(6.0))
                    .border_t_1()
                    .border_color(color(&t.border))
                    .text_size(px(10.5))
                    .text_color(color(&t.text_muted))
                    .child(tr("单击打开 · 右键在资源管理器中定位", "Click to open · Right-click to reveal")),
            )
            .child(self.region_probe(0));
        self.anchored(layout, card)
    }

    /// One file's preview: image, bounded text/code, or file details.
    fn file_preview(&self, path: &str, width: f32) -> gpui::Div {
        let t = self.tokens.theme(self.dark).clone();
        let name = file_name(path);
        let size = self.cache.sizes.get(path).copied().flatten().map(format_size);
        let mut panel = self.surface(width);
        if crate::hover::content::local_raster_path(path) {
            let max_height = self.layout.map_or(300.0, |layout| (layout.height - 70.0).clamp(1.0, 300.0));
            let caption = match self.cache.images.get(path) {
                Some(Slot::Ready(image)) => format!("{} × {}{}", image.bitmap.width as u32, image.bitmap.height as u32,
                    size.map(|size| format!(" · {size}")).unwrap_or_default()),
                _ => size.unwrap_or_default(),
            };
            panel = panel
                .child(div().p(px(8.0)).flex().justify_center().child(self.image_block(path, width - 16.0, max_height)))
                .child(caption_block(&t, name, caption));
        } else if crate::hover::content::local_text_path(path) {
            panel = panel.child(self.text_block(path, name, size, &t));
        } else {
            let detail = if crate::hover::content::local_video_path(path) {
                tr("视频文件 · 单击打开播放", "Video file · Click to play")
            } else {
                tr("此类型不提供内容预览", "No content preview for this type")
            };
            panel = panel
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.0))
                        .py(px(18.0))
                        .px(px(12.0))
                        .text_size(px(11.0))
                        .text_color(color(&t.text_muted))
                        .children(self.icon(file_icon(path), 28.0, color(&t.text_muted)))
                        .child(detail),
                )
                .child(caption_block(&t, name, folder_of(path)));
        }
        panel.child(self.region_probe(1))
    }

    fn text_block(&self, path: &str, name: String, size: Option<String>, t: &crate::preview::ThemeTokens) -> AnyElement {
        let header = |label: String| {
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(12.0))
                .pt(px(9.0))
                .pb(px(7.0))
                .border_b_1()
                .border_color(color(&t.border))
                .child(div().flex_1().min_w_0().truncate().font_weight(gpui::FontWeight::MEDIUM).child(name.clone()))
                .child(div().flex_none().text_size(px(10.5)).text_color(color(&t.text_muted)).child(label))
        };
        match self.cache.texts.get(path) {
            Some(Slot::Ready(preview)) => {
                let palette = syntax_palette(self.dark);
                let highlights = text_preview::highlight(preview.language, &preview.lines);
                let mut body = div()
                    .id("hover-card-text")
                    .min_h_0()
                    .max_h(px(360.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.text_scroll)
                    .px(px(12.0))
                    .py(px(8.0))
                    .font_family(monospace_family())
                    .text_size(px(12.0))
                    .line_height(relative(1.5));
                for (line, spans) in preview.lines.iter().zip(highlights) {
                    let styled = StyledText::new(if line.is_empty() { " ".to_owned() } else { line.clone() })
                        .with_highlights(spans.into_iter().map(|(range, token)| {
                            (range, HighlightStyle { color: Some(palette(token)), ..Default::default() })
                        }));
                    body = body.child(div().whitespace_nowrap().child(styled));
                }
                let mut label = preview.language.label().to_owned();
                if let Some(size) = size {
                    label.push_str(&format!(" · {size}"));
                }
                if preview.encoding != "UTF-8" {
                    label.push_str(&format!(" · {}", preview.encoding));
                }
                let mut block = div().flex().flex_col().min_h_0().child(header(label)).child(body);
                if preview.truncated {
                    block = block.child(
                        div()
                            .px(px(12.0))
                            .py(px(5.0))
                            .border_t_1()
                            .border_color(color(&t.border))
                            .text_size(px(10.5))
                            .text_color(color(&t.text_muted))
                            .child(format!("{} {} {}", tr("仅预览前", "Showing the first"), preview.lines.len(), tr("行", "lines"))),
                    );
                }
                block.into_any_element()
            }
            Some(Slot::Failed(error)) => div()
                .flex()
                .flex_col()
                .child(header(size.unwrap_or_default()))
                .child(div().p(px(12.0)).text_color(color(&t.text_muted)).child(if error == "Binary file" {
                    tr("不是文本文件，无法预览", "Not a text file").to_owned()
                } else {
                    format!("{} {error}", tr("无法读取：", "Cannot read:"))
                }))
                .into_any_element(),
            _ => div()
                .flex()
                .flex_col()
                .child(header(size.unwrap_or_default()))
                .child(div().h(px(120.0)))
                .into_any_element(),
        }
    }
}

impl Render for HoverCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .size_full()
            .relative()
            .when(self.backdrop, |root| root.bg(color(&self.tokens.theme(self.dark).secondary)));
        let (Some(layout), Some(content), true) = (self.layout, self.content.clone(), self.visible) else {
            return root.into_any_element();
        };
        let mut root = root;
        let epoch = self.epoch;
        match &content {
            Content::Rich(card) => {
                root = root.child(self.rich_card(card, layout));
            }
            Content::Files(card) if card.entries().count() == 1 && card.focus.is_some() => {
                let path = card.entries().next().unwrap().1.to_owned();
                root = root.child(self.anchored(layout, self.file_preview(&path, layout.card_width)));
            }
            Content::Files(card) => {
                root = root.child(self.files_card(card, layout, cx));
                if let (Some(focus), true) = (self.focus, layout.preview_width > 0.0) {
                    if let Some(path) = card.paths.get(focus).map(|path| path.trim().to_owned()) {
                        let anchor = match layout.anchor {
                            CardAnchor::Cursor(_) => layout.anchor,
                            CardAnchor::Menu { work, scale, .. } => {
                                let row_top = self.row_tops.borrow().get(&focus).copied()
                                    .unwrap_or(layout.anchor_y() + FILES_HEAD + focus as f32 * FILE_ROW);
                                let top = layout.window.1 + ((row_top - 8.0) * layout.scale).round() as i32;
                                CardAnchor::Menu { top, work, scale }
                            }
                        };
                        let preview = CardLayout {
                            card_x: layout.preview_x,
                            card_width: layout.preview_width,
                            anchor,
                            ..layout
                        };
                        let panel = div()
                            .absolute()
                            .inset_0()
                            .child(self.anchored(preview, self.file_preview(&path, preview.card_width)));
                        root = if self.fade_in {
                            root.child(panel.with_animation(
                                SharedString::from(format!("hover-card-preview-{epoch}-{focus}")),
                                motion::enter(motion::POPUP_ENTER, motion::EASE_OUT),
                                |element, value| element.opacity(value),
                            ))
                        } else {
                            root.child(panel)
                        };
                    }
                }
            }
            _ => {}
        }
        if !matches!(&content, Content::Files(card) if card.entries().count() > 1) || self.focus.is_none() {
            self.regions.borrow_mut().remove(&1);
        }
        let regions = self.regions.clone();
        let previous = self.last_regions.clone();
        let handle = window.window_handle().downcast::<Self>();
        let root = if self.fade_in {
            root.with_animation(
                SharedString::from(format!("hover-card-{epoch}")),
                motion::enter(Duration::from_millis(110), motion::EASE_OUT),
                |element, value| element.opacity(0.4 + 0.6 * value),
            ).into_any_element()
        } else {
            root.into_any_element()
        };
        div()
            .size_full()
            .child(root)
            .child(
                canvas(
                    move |_, _, cx| {
                        let mut indexed: Vec<_> = regions.borrow().iter().map(|(index, rect)| (*index, *rect)).collect();
                        indexed.sort_by(|a, b| a.0.cmp(&b.0));
                        let rectangles: Vec<_> = indexed.into_iter().map(|(_, rect)| rect).collect();
                        if rectangles.is_empty() || *previous.borrow() == rectangles {
                            return;
                        }
                        *previous.borrow_mut() = rectangles.clone();
                        cx.defer(move |cx| {
                            if let Some(handle) = handle {
                                let _ = handle.update(cx, |this, window, cx| {
                                    if this.visible && this.epoch == epoch {
                                        let _ = platform::overlay_set_regions(window, rectangles);
                                        if this.publish_pending {
                                            this.request_tracking_frame(window, cx);
                                        } else {
                                            this.report_move();
                                        }
                                    }
                                });
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }
}

fn caption_block(t: &crate::preview::ThemeTokens, name: String, detail: String) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .px(px(12.0))
        .pb(px(10.0))
        .child(div().truncate().font_weight(gpui::FontWeight::MEDIUM).child(name))
        .child(div().truncate().text_size(px(11.0)).text_color(color(&t.text_muted)).child(detail))
        .into_any_element()
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}
fn folder_of(path: &str) -> String {
    Path::new(path).parent().map(|parent| parent.display().to_string()).unwrap_or_default()
}
fn file_icon(path: &str) -> &'static str {
    if crate::hover::content::local_raster_path(path) {
        "image"
    } else if crate::hover::content::local_text_path(path) {
        "text"
    } else {
        "file"
    }
}

pub(crate) fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn monospace_family() -> SharedString {
    SharedString::from("Cascadia Mono")
}

/// One Light / One Dark token colors.
fn syntax_palette(dark: bool) -> impl Fn(Token) -> gpui::Hsla {
    move |token| {
        let hex = match (dark, token) {
            (false, Token::Keyword) => 0xa626a4,
            (false, Token::String) => 0x50a14f,
            (false, Token::Comment) => 0xa0a1a7,
            (false, Token::Number) => 0x986801,
            (false, Token::Name) => 0x4078f2,
            (false, Token::Meta) => 0x0184bc,
            (true, Token::Keyword) => 0xc678dd,
            (true, Token::String) => 0x98c379,
            (true, Token::Comment) => 0x7f848e,
            (true, Token::Number) => 0xd19a66,
            (true, Token::Name) => 0x61afef,
            (true, Token::Meta) => 0x56b6c2,
        };
        gpui::rgb(hex).into()
    }
}

#[cfg(windows)]
fn window_visible(hwnd: isize) -> bool {
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsWindowVisible};
    hwnd != 0 && unsafe { IsWindowVisible(HWND(hwnd as *mut _)) }.as_bool()
}
#[cfg(not(windows))]
fn window_visible(_: isize) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiding_card_releases_cached_images_and_rejects_late_loads_after_reopen() {
        use crate::native_content::image_holders::image_has_holders;
        let mut cache = CardCache::default();
        let generation = cache.generation;
        let path = "shared.png".to_string();
        let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            11, 7, image::Rgba([103, 198, 77, 255]),
        ));
        let bitmap = native_content::display_image(&image, 11.0, 7.0, 7).unwrap();
        let id = bitmap.image.id();
        cache.images.insert(path.clone(), Slot::Loading);
        cache.texts.insert("note.txt".into(), Slot::Loading);
        cache.sizes.insert(path.clone(), Some(42));
        // A row change while visible can reuse the load already in progress.
        cache.for_load(generation).unwrap().images.insert(path.clone(), Slot::Ready(bitmap.into()));
        assert!(image_has_holders(id));
        cache.retire();
        assert!(cache.images.is_empty() && cache.texts.is_empty() && cache.sizes.is_empty());
        assert!(!image_has_holders(id));
        cache.images.insert(path, Slot::Loading);
        assert!(cache.for_load(generation).is_none(), "same path, different opening");
        assert!(cache.for_load(cache.generation).is_some());
    }

    #[test]
    fn list_card_centers_the_measured_height_and_clamps_only_when_needed() {
        let work = (-1920, -120, 0, 1080);
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for y in [-119, 80, 450, 900, 1079] {
                let cursor = CursorAnchor::new((-1560, y), work, scale);
                let layout = layout_beside((-1900, -1270), CardAnchor::Cursor(cursor), RICH_WIDTH, 0.0, None).unwrap();
                let (from_top, min_height) = layout.center_column();
                for h in [86.0, 180.0, 350.0, layout.height] {
                    let distance = MARGIN + h.max(min_height) / 2.0;
                    let center = if from_top { distance } else { layout.height + 2.0 * MARGIN - distance };
                    let center = layout.window.1 as f32 + center * layout.scale;
                    let half = (MARGIN + h / 2.0) * layout.scale;
                    let expected = (y as f32).clamp(work.1 as f32 + half, work.3 as f32 - half);
                    assert!((center - expected).abs() <= 0.5, "{layout:?} height {h}");
                }
            }
        }
    }

    #[test]
    fn list_card_flips_shrinks_and_never_covers_the_owner() {
        let cursor = CursorAnchor::new((640, 360), (0, 0, 1280, 680), 1.5);
        let files = |edges| layout_beside(edges, CardAnchor::Cursor(cursor), FILES_WIDTH, TEXT_PREVIEW_WIDTH, Some(false));
        let right = files((200, 650)).unwrap();
        assert!(right.right);
        assert_eq!(right.preview_width, 0.0);
        assert_eq!(right.card_width, FILES_WIDTH);
        let narrow = files((360, 970)).unwrap();
        assert!(!narrow.right);
        assert!(narrow.card_width < FILES_WIDTH && narrow.height < MAX_HEIGHT);
        assert_eq!(narrow.window.0, 0);
        assert!(narrow.window.0 + narrow.window.2 <= 360);
        assert!(files((90, 1200)).is_none());
    }

    #[test]
    fn list_card_tracks_height_but_stays_outside_the_entire_split_window() {
        let cursor = CursorAnchor::new((-1700, 500), (-3360, -120, 0, 1980), 1.5);
        let owner = (-2200, -1160);
        let row = [-2100, 470, -1250, 540];
        for right in [false, true] {
            let mut layout = layout_beside(owner, CardAnchor::Cursor(cursor), FILES_WIDTH, PREVIEW_WIDTH, Some(right)).unwrap();
            assert_eq!(layout.right, right);
            assert_eq!(layout.preview_width, PREVIEW_WIDTH);
            assert_eq!(layout.preview_x > layout.card_x, right);
            let (x, y, w, _) = layout.window;
            assert_eq!(if right { x - owner.1 } else { owner.0 - (x + w) }, 3);
            let now = Instant::now();
            let mut motion = None;
            assert!(!layout.track(row, (-1260, 500), &mut motion, now));
            assert!(layout.track(row, (-1270, 530), &mut motion, now));
            assert_eq!((layout.window.0, layout.window.1), (x, y + 30));
            assert!(!layout.track(row, (x, 480), &mut motion, now), "entering the preview must freeze it");
            assert_eq!(layout.window.1, y + 30);
        }
    }

    #[test]
    fn row_switch_moves_only_the_center_and_finishes_at_the_live_pointer() {
        let now = Instant::now();
        let cursor = CursorAnchor::new((1100, 610), (0, 0, 2400, 1200), 1.0);
        let row = [1000, 590, 1400, 650];
        let mut layout = layout_beside(
            (900, 1500), CardAnchor::Cursor(cursor), FILES_WIDTH, TEXT_PREVIEW_WIDTH, Some(false),
        ).unwrap();
        let (x, y, w, _) = layout.window;
        assert!(x + w <= 900);
        let mut motion = layout.start_motion(Some((false, 490)), now);
        assert_eq!(layout.window.1, y - 120);
        assert!(layout.track(row, (1100, 630), &mut motion, now + Duration::from_millis(40)));
        assert!((y - 119..y + 20).contains(&layout.window.1));
        assert_eq!(layout.window.0, x);
        assert!(layout.track(row, (1110, 640), &mut motion, now + Duration::from_millis(200)));
        assert_eq!((layout.window.0, layout.window.1), (x, y + 30));
        assert!(motion.is_none());
    }

    #[test]
    fn changing_sides_skips_motion_and_entering_the_preview_cancels_it() {
        let now = Instant::now();
        let cursor = CursorAnchor::new((1100, 610), (0, 0, 2400, 1200), 1.0);
        let mut layout = layout_beside(
            (900, 1500), CardAnchor::Cursor(cursor), RICH_WIDTH, 0.0, Some(true),
        ).unwrap();
        let target = layout.window;
        assert!(layout.start_motion(Some((false, 480)), now).is_none());
        assert!(layout.start_motion(Some((true, -80)), now).is_none());
        assert_eq!(layout.window, target);
        let mut motion = layout.start_motion(Some((true, 480)), now);
        assert!(motion.is_some());
        let at_leave = layout.window;
        assert!(!layout.track([1000, 590, 1400, 650], (1550, 603), &mut motion, now));
        assert!(motion.is_none());
        assert_eq!(layout.window, at_leave);
    }

    fn place(
        owner: (i32, i32, i32, i32), top: i32, work: (i32, i32, i32, i32), scale: f64,
        card: f32, preview: f32, right: Option<bool>,
    ) -> Option<CardLayout> {
        layout_beside((owner.0, owner.2), CardAnchor::Menu { top, work, scale }, card, preview, right)
    }

    #[test]
    fn card_prefers_the_right_side_and_puts_the_preview_outside() {
        let work = (0, 0, 1920, 1040);
        let layout = place((100, 100, 500, 800), 300, work, 1.0, FILES_WIDTH, PREVIEW_WIDTH, None).unwrap();
        assert_eq!(layout.window.0, 500 + 8 - 10);
        assert_eq!((layout.card_x, layout.preview_x), (MARGIN, MARGIN + FILES_WIDTH + CASCADE_GAP));
        assert_eq!(layout.window.1, 290);
        let left = place((1400, 100, 1900, 800), 300, work, 1.0, FILES_WIDTH, PREVIEW_WIDTH, None).unwrap();
        assert!(left.window.0 + left.window.2 <= 1400 - 8 + 10);
        assert!(left.preview_x < left.card_x, "the cascade stays on the outer side");
    }

    #[test]
    fn card_shrinks_or_drops_the_preview_and_never_covers_the_owner() {
        let work = (0, 0, 1000, 800);
        let tight = place((0, 0, 500, 700), 20, work, 1.0, FILES_WIDTH, PREVIEW_WIDTH, None).unwrap();
        assert!(tight.preview_width < PREVIEW_WIDTH);
        assert!(tight.window.0 >= 500 - 10 + 8);
        assert!(place((0, 0, 950, 700), 20, work, 1.0, RICH_WIDTH, 0.0, None).is_none());
        let scaled = place((100, 100, 500, 800), 300, (0, 0, 3840, 2080), 2.0, RICH_WIDTH, 0.0, None).unwrap();
        assert_eq!(scaled.window.2, ((2.0 * MARGIN + RICH_WIDTH) * 2.0) as i32);
        assert!(scaled.window.1 + scaled.window.3 <= 2080);
    }

    #[test]
    fn card_side_comes_from_room_and_stays_for_a_warm_session() {
        let work = (0, 0, 1120, 640);
        // Right 212, left 552: start on the left whatever the card needs.
        let owner = (560, 40, 900, 600);
        assert!(!place(owner, 100, work, 1.0, RICH_WIDTH, 0.0, None).unwrap().right);
        // A locked right side holds while the card still fits there...
        // Right 432, left 332: both fit a 300 card.
        let owner = (340, 40, 680, 600);
        assert!(place(owner, 100, work, 1.0, FILES_WIDTH, 0.0, Some(true)).unwrap().right);
        assert!(!place(owner, 100, work, 1.0, FILES_WIDTH, 0.0, Some(false)).unwrap().right);
        // ...and only moves when the card cannot fit on it at all.
        let owner = (560, 40, 900, 600);
        assert!(!place(owner, 100, work, 1.0, FILES_WIDTH, 0.0, Some(true)).unwrap().right);
    }

    #[test]
    fn split_cards_face_outward_and_never_glide_across_the_lists() {
        let work = (-3360, -120, 0, 1980);
        let owner = (-2200, 100, -1160, 1200);
        let files = |owner, right| {
            place(owner, 300, work, 1.5, FILES_WIDTH, PREVIEW_WIDTH, Some(right)).unwrap()
        };
        let history = files(owner, false);
        let favorites = files(owner, true);
        assert!(history.preview_x < history.card_x);
        assert!(favorites.preview_x > favorites.card_x);
        assert_eq!(history.window.0 as f32 + (history.card_x + history.card_width) * 1.5, (owner.0 - 12) as f32);
        assert_eq!(favorites.window.0 as f32 + favorites.card_x * 1.5, (owner.2 + 12) as f32);
        assert!(!history.can_glide_to(&favorites));
        assert!(!favorites.can_glide_to(&history));
        let rich = place(owner, 500, work, 1.5, RICH_WIDTH, 0.0, Some(false)).unwrap();
        assert!(!rich.can_glide_to(&history));
        assert!(history.can_glide_to(&rich));
        assert!(files((-3170, 100, -1800, 1200), false).right);
        assert!(!files((-1560, 100, -190, 1200), true).right);
    }

    #[test]
    fn card_follows_rows_after_the_window_is_clamped_to_the_work_area() {
        let work = (0, 0, 1920, 1000);
        let owner = (100, 100, 500, 1000);
        let top = place(owner, 200, work, 1.0, FILES_WIDTH, 0.0, None).unwrap();
        assert_eq!((top.window.1, top.anchor_y()), (190, MARGIN));
        // Lower rows share one clamped window; the card top still differs.
        let low = place(owner, 800, work, 1.0, FILES_WIDTH, 0.0, None).unwrap();
        let lower = place(owner, 900, work, 1.0, FILES_WIDTH, 0.0, None).unwrap();
        assert_eq!(low.window, lower.window);
        assert_eq!(low.window.1 + low.window.3, 1000);
        assert_eq!(low.window.1 as f32 + low.anchor_y(), 800.0);
        assert_eq!(lower.window.1 as f32 + lower.anchor_y(), 900.0);
        let scaled = place(owner, 1600, (0, 0, 3840, 2000), 2.0, FILES_WIDTH, 0.0, None).unwrap();
        assert_eq!(scaled.window.1 as f32 + scaled.anchor_y() * 2.0, 1600.0);
    }

    #[test]
    fn sizes_are_short_labels() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(4096), "4.0 KB");
        assert_eq!(format_size(3 * 1024 * 1024 + 1024 * 100), "3.1 MB");
    }
}
