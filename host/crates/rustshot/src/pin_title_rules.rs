//! Single-line pin labels and display-independent placement for both desktop backends.
#[cfg(windows)]
pub(crate) use crate::pin_model::Placement;

#[cfg(target_os = "macos")]
pub(crate) struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// 新贴图登记时的默认标题（中文持久化）；视为未设置，不显示标题条。
pub(crate) const DEFAULT_TITLE: &str = "贴图";
pub(crate) const MAX_TITLE_CHARS: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TitlePosition {
    #[default]
    Bottom,
    Top,
}
impl TitlePosition {
    fn other(self) -> Self {
        match self {
            Self::Bottom => Self::Top,
            Self::Top => Self::Bottom,
        }
    }
}

/// 标题条要显示的文字；空白和默认标题都不显示。
pub(crate) fn visible_title(title: &str) -> Option<&str> {
    let title = title.trim();
    (!title.is_empty() && title != DEFAULT_TITLE).then_some(title)
}

/// 单行：控制字符（含粘贴进来的换行）换成空格，去首尾空白并限长。
pub(crate) fn normalize_title(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    text.trim().chars().take(MAX_TITLE_CHARS).collect()
}

/// 标题条左上角：默认在主窗口下方（或上方）居中；首选一侧超出工作区而另一侧放得下时换边，
/// 横向尽量留在工作区内。结果只依赖主窗口矩形，从不与主窗口重叠。
pub(crate) fn strip_origin(
    owner: Placement,
    size: (u32, u32),
    gap: i32,
    side: TitlePosition,
    work: Placement,
) -> (i32, i32) {
    let (width, height) = (i64::from(size.0), i64::from(size.1));
    let gap = i64::from(gap.max(0));
    let top = |side| match side {
        TitlePosition::Bottom => i64::from(owner.y) + i64::from(owner.height) + gap,
        TitlePosition::Top => i64::from(owner.y) - gap - height,
    };
    let (work_top, work_bottom) = (
        i64::from(work.y),
        i64::from(work.y) + i64::from(work.height),
    );
    let fits = |y: i64| y >= work_top && y + height <= work_bottom;
    let y = if fits(top(side)) || !fits(top(side.other())) {
        top(side)
    } else {
        top(side.other())
    };
    let mut x = i64::from(owner.x) + (i64::from(owner.width) - width).div_euclid(2);
    let (work_left, work_right) = (i64::from(work.x), i64::from(work.x) + i64::from(work.width));
    if width <= work_right - work_left {
        x = x.clamp(work_left, work_right - width);
    }
    let clamp = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    (clamp(x), clamp(y))
}
