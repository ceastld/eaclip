//! Mac workspace actions share RustShot's recipe encoding with Windows.
//! A stored action contains only a name, a shortcut and a checked recipe.
//! No file names, programs, URLs, screen coordinates or pixels are stored.
use cliphost_core::i18n::tr;
use rustshot::quick_action::{
    valid_id, valid_name, HistoryPolicy, QuickRecipe, Source, Step, BUILTIN_PRESETS, MAX_ACTIONS,
    MAX_ACTION_HOTKEYS,
};
use serde::{Deserialize, Serialize};

const LIMIT: usize = 64 * 1024;
pub const FIRST: u32 = 25;
pub const LAST: u32 = FIRST + MAX_ACTIONS as u32 - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Image,
    Pin,
    Save,
    CopyPin,
    CopySave,
    SavePin,
    CopySavePin,
    Text,
    Table,
    Qr,
    Open,
}

impl Output {
    pub(crate) const ALL: [Self; 11] = [
        Self::Image,
        Self::Pin,
        Self::Save,
        Self::CopyPin,
        Self::CopySave,
        Self::SavePin,
        Self::CopySavePin,
        Self::Text,
        Self::Table,
        Self::Qr,
        Self::Open,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Image => tr("复制", "Copy"),
            Self::Save => tr("快存", "Quick Save"),
            Self::Pin => tr("贴图", "Pin"),
            Self::CopyPin => tr("复制并贴图", "Copy and pin"),
            Self::CopySave => tr("复制并快存", "Copy and save"),
            Self::SavePin => tr("快存并贴图", "Save and pin"),
            Self::CopySavePin => tr("复制、快存并贴图", "Copy, save and pin"),
            Self::Text => tr("识字复制", "OCR and copy"),
            Self::Table => tr("表格复制", "Copy table"),
            Self::Qr => tr("扫码复制", "Copy code"),
            Self::Open => tr("扫码打开", "Open code"),
        }
    }

    pub(crate) fn steps(self) -> [Option<Step>; 3] {
        use Step::*;
        match self {
            Self::Image => [Some(CopyImage), None, None],
            Self::Pin => [Some(Pin), None, None],
            Self::Save => [Some(QuickSave), None, None],
            Self::CopyPin => [Some(CopyImage), Some(Pin), None],
            Self::CopySave => [Some(CopyImage), Some(QuickSave), None],
            Self::SavePin => [Some(QuickSave), Some(Pin), None],
            Self::CopySavePin => [Some(CopyImage), Some(QuickSave), Some(Pin)],
            Self::Text => [Some(OcrCopy), None, None],
            Self::Table => [Some(TableCopy), None, None],
            Self::Qr => [Some(QrCopy), None, None],
            Self::Open => [Some(QrOpen), None, None],
        }
    }

    pub(crate) fn saves(self) -> bool {
        self.steps().contains(&Some(Step::QuickSave))
    }

    pub fn copies(self) -> bool {
        self.steps()
            .into_iter()
            .flatten()
            .any(Step::writes_clipboard)
    }

    pub(crate) fn recognition(self) -> bool {
        matches!(self, Self::Text | Self::Table | Self::Qr | Self::Open)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub source: Source,
    pub edit: bool,
    pub output: Output,
    pub keep_history: bool,
}

impl Plan {
    pub(crate) fn recipe(self) -> QuickRecipe {
        QuickRecipe {
            source: self.source,
            edit: self.edit,
            steps: self.output.steps(),
            history: if self.keep_history {
                HistoryPolicy::Inherit
            } else {
                HistoryPolicy::Never
            },
        }
    }

    fn checked(recipe: QuickRecipe) -> Option<Self> {
        recipe.validate().ok()?;
        if !matches!(
            recipe.source,
            Source::Region | Source::CurrentScreen | Source::LastRegion
        ) {
            return None;
        }
        // Refuse anything the native backend cannot execute in the exact
        // requested order. Never silently drop, reorder or substitute steps.
        let output = Output::ALL
            .into_iter()
            .find(|op| op.steps() == recipe.steps)?;
        let keep_history = recipe.history == HistoryPolicy::Inherit;
        if output.recognition() && keep_history {
            return None;
        }
        Some(Self {
            source: recipe.source,
            edit: recipe.edit,
            output,
            keep_history,
        })
    }

    pub(crate) fn summary(self) -> String {
        let mut name = self.recipe().summary();
        if self.output.saves() && !self.keep_history {
            name.push_str(tr(" · 不加入图库", " · Skip gallery"));
        }
        name
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Flow {
    pub id: String,
    pub name: String,
    pub code: u32,
    pub enabled: bool,
    pub menu: bool,
    // 0 is unbound. The other values index the same modifier and physical
    // key sets as the native global shortcut editor (six sets, 36 keys).
    pub key: u16,
}

impl Flow {
    pub fn plan(&self) -> Option<Plan> {
        Plan::checked(QuickRecipe::unpack(self.code).ok()??)
    }

    pub(crate) fn titles(&self) -> (&str, &str) {
        for p in BUILTIN_PRESETS {
            if self.id == p.id && self.name == p.name.0 {
                return (p.name.0, p.name.1);
            }
        }
        (&self.name, &self.name)
    }

    pub(crate) fn title(&self) -> &str {
        let (zh, en) = self.titles();
        if cliphost_core::i18n::is_english() {
            en
        } else {
            zh
        }
    }

    pub(crate) fn preset(&self) -> Option<Self> {
        defaults().find(|preset| preset.id == self.id)
    }
}

fn defaults() -> impl Iterator<Item = Flow> {
    BUILTIN_PRESETS.into_iter().filter_map(|p| {
        Plan::checked(p.recipe)?;
        Some(Flow {
            id: p.id.into(),
            name: p.name.0.into(),
            code: p.recipe.pack().ok()?,
            enabled: true,
            // Existing top-level commands remain independently available.
            menu: matches!(
                p.id,
                "copy-pin" | "table-copy" | "qr-copy" | "qr-open" | "last-copy" | "screen-save"
            ),
            key: 0,
        })
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    version: u32,
    pub rows: Vec<Flow>,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            version: 1,
            rows: defaults().collect(),
        }
    }
}

pub(crate) fn invalid() -> &'static str {
    tr(
        "截图流程格式无效，已保留原设置。",
        "Invalid capture actions. Previous settings were kept.",
    )
}

pub(crate) const KEYS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
pub(crate) const MASKS: [&str; 6] = ["⌥⌘", "⌃⌘", "⌃⌥⌘", "⌥⇧⌘", "⌃⇧⌘", "⌃⌥⇧⌘"];

pub(crate) fn chord(k: u16) -> Option<String> {
    let i = k.checked_sub(1)? as usize;
    Some(format!(
        "{}{}",
        MASKS.get(i / KEYS.len())?,
        KEYS.as_bytes()[i % KEYS.len()] as char
    ))
}

pub(crate) fn key_code(key: &str, m: &gpui::Modifiers) -> Option<u16> {
    if !m.platform || m.function || key.len() != 1 {
        return None;
    }
    let mask: u16 = match (m.alt, m.control) {
        (true, false) => 0,
        (false, true) => 1,
        (true, true) => 2,
        _ => return None,
    } + if m.shift { 3 } else { 0 };
    Some(1 + mask * KEYS.len() as u16 + KEYS.find(&key.to_ascii_uppercase())? as u16)
}

// Preserve emoji sequences and script shaping when rendering a title.
// Joiners and variation selectors alone cannot distinguish menu commands.
fn title_key(title: &str) -> impl Iterator<Item = char> + '_ {
    title
        .chars()
        .filter(|c| {
            !matches!(*c,
                '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}'
            )
        })
        .flat_map(char::to_lowercase)
}

impl Profile {
    pub(crate) fn new_action(&self) -> Option<Flow> {
        let id = (1..=51)
            .map(|n| format!("user-{n}"))
            .find(|id| !self.rows.iter().any(|row| row.id == *id))?;
        Some(Flow {
            id,
            name: String::new(),
            key: 0,
            enabled: true,
            menu: true,
            code: QuickRecipe::default().pack().ok()?,
        })
    }

    fn validate(&self) -> Result<(), &'static str> {
        let preset_count = defaults().count();
        if self.version != 1
            || self.rows.len() > preset_count + 51
            || defaults().any(|p| !self.rows.iter().any(|row| row.id == p.id))
        {
            return Err(invalid());
        }
        let mut assigned = 0;
        for (i, row) in self.rows.iter().enumerate() {
            let custom = row
                .id
                .strip_prefix("user-")
                .and_then(|n| n.parse::<u8>().ok())
                .is_some_and(|n| (1..=51).contains(&n) && row.id == format!("user-{n}"));
            if !valid_id(&row.id)
                || (!custom && row.preset().is_none())
                || self.rows[..i].iter().any(|r| r.id == row.id)
                || row.plan().is_none()
            {
                return Err(invalid());
            }
            if !valid_name(&row.name)
                || row.name.trim() != row.name
                || !title_key(&row.name).any(|c| !c.is_whitespace())
                || row.name.chars().any(|c| {
                    matches!(c,
                        '\u{00ad}' | '\u{061c}' | '\u{200b}' | '\u{200e}'..='\u{200f}'
                        | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
                    )
                })
            {
                return Err(tr(
                    "请输入有效名称，最多 256 字节。",
                    "Enter a valid name up to 256 bytes.",
                ));
            }
            if self.rows[..i].iter().any(|r| {
                let (a, b) = r.titles();
                let (x, y) = row.titles();
                title_key(a).eq(title_key(x)) || title_key(b).eq(title_key(y))
            }) {
                return Err(tr("此名称已被使用。", "That name is already in use."));
            }
            if row.key == 0 {
                continue;
            }
            if chord(row.key).is_none_or(|s| {
                matches!(s.as_str(), "⌥⌘N" | "⌥⇧⌘V" | "⌃⌘Q" | "⌃⌘F" | "⌥⌘H" | "⌥⌘D")
            }) {
                return Err(tr(
                    "此快捷键已保留，请换一个。",
                    "This shortcut is reserved. Choose another.",
                ));
            }
            assigned += 1;
            if assigned > MAX_ACTION_HOTKEYS {
                return Err(tr(
                    "最多绑定 16 个流程快捷键。",
                    "Assign up to 16 action shortcuts.",
                ));
            }
            if row.enabled && self.rows[..i].iter().any(|r| r.enabled && r.key == row.key) {
                return Err(tr(
                    "其他流程已使用此快捷键。",
                    "Another action uses this shortcut.",
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn revised(
        &self,
        original: Option<&Flow>,
        change: Option<Flow>,
    ) -> Result<Self, &'static str> {
        let mut next = self.clone();
        if let Some(old) = original {
            let index = next
                .rows
                .iter()
                .position(|row| row == old)
                .ok_or_else(invalid)?;
            match change {
                Some(row) if row.id == old.id => next.rows[index] = row,
                None if old.preset().is_none() => {
                    next.rows.remove(index);
                }
                _ => return Err(invalid()),
            }
        } else {
            let row = change.ok_or_else(invalid)?;
            if row.preset().is_some() {
                return Err(invalid());
            }
            next.rows.push(row);
        }
        next.validate()?;
        Ok(next)
    }

    fn load(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.is_empty() || bytes.len() > LIMIT {
            return Err(invalid());
        }
        let profile: Self = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        profile.validate()?;
        Ok(profile)
    }

    fn resolve(&self, command: u32, expected: u64, live: u64) -> Option<Plan> {
        if expected == 0 || live != expected || command > LAST {
            return None;
        }
        let row = self.rows.get(command.checked_sub(FIRST)? as usize)?;
        row.enabled.then(|| row.plan()).flatten()
    }
}

#[cfg(target_os = "macos")]
#[path = "macos_flow_session.rs"]
mod session;
#[cfg(all(target_os = "macos", debug_assertions))]
pub(crate) use session::install_fixture;
#[cfg(target_os = "macos")]
pub(crate) use session::{apply, run, snapshot};
#[cfg(target_os = "macos")]
pub use session::{current, dispatch, install};

#[cfg(test)]
#[path = "macos_flow_tests.rs"]
mod tests;
