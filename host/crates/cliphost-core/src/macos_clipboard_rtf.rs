//! Read text and a small, explicit set of formatting controls. Never hand
//! untrusted RTF, embedded objects, links or attachments to a document loader.
use super::{Rgb, Runs, Style, MAX_DEPTH, MAX_RICH_BYTES};
use encoding_rs::{Encoding, WINDOWS_1252};
use std::fmt::Write;

#[derive(Clone, Copy)]
struct State {
    style: Style,
    skip: bool,
    hidden: bool,
    table: bool,
    fallback: usize,
    encoding: &'static Encoding,
}

struct Reader {
    state: State,
    skip_chars: usize,
    pending: Vec<u8>,
    runs: Runs,
    colors: Vec<Option<Rgb>>,
    color: Option<Rgb>,
}

impl Reader {
    fn byte(&mut self, b: u8) -> Option<()> {
        if self.skip_chars > 0 {
            self.skip_chars -= 1;
        } else if !self.state.skip && self.state.table && b == b';' {
            if self.colors.len() >= 256 {
                return None;
            }
            self.colors.push(self.color.take());
        } else if !self.state.skip && !self.state.hidden && !self.state.table {
            self.pending.push(b);
        }
        Some(())
    }

    fn flush(&mut self) -> Option<()> {
        if !self.pending.is_empty() {
            let decoded = self
                .state
                .encoding
                .decode_without_bom_handling_and_without_replacement(&self.pending)?;
            for c in decoded.encode_utf16() {
                self.runs.push(self.state.style, c);
            }
            self.pending.clear();
        }
        (!self.runs.invalid).then_some(())
    }

    fn symbol(&mut self, unit: u16) {
        if self.skip_chars > 0 {
            self.skip_chars -= 1;
        } else if !self.state.skip && !self.state.hidden && !self.state.table {
            self.runs.push(self.state.style, unit);
        }
    }

    fn control(&mut self, word: &str, n: Option<i32>) -> Option<()> {
        if self.state.skip {
            return Some(());
        }
        let enabled = n != Some(0);
        match word {
            "fonttbl" | "stylesheet" | "info" | "pict" | "shppict" | "nonshppict" | "object"
            | "objdata" | "objclass" | "objname" | "nextgraphic" | "attachment" | "filetbl"
            | "datastore" | "fldinst" | "generator" | "listtable" | "listoverridetable"
            | "header" | "footer" | "annotation" | "xmlopen" | "xmlattrname" | "xmlattrvalue"
            | "footnote" | "shp" => self.state.skip = true,
            "colortbl" => self.state.table = true,
            "red" | "green" | "blue" if self.state.table => {
                let index = match word {
                    "red" => 0,
                    "green" => 1,
                    _ => 2,
                };
                self.color.get_or_insert([0; 3])[index] = u8::try_from(n?).ok()?;
            }
            "ansicpg" => {
                self.state.encoding = match n? {
                    65001 => encoding_rs::UTF_8,
                    936 => encoding_rs::GBK,
                    950 => encoding_rs::BIG5,
                    932 => encoding_rs::SHIFT_JIS,
                    949 => encoding_rs::EUC_KR,
                    page => Encoding::for_label(format!("windows-{page}").as_bytes())?,
                }
            }
            "mac" => self.state.encoding = encoding_rs::MACINTOSH,
            "v" => self.state.hidden = enabled,
            "plain" => {
                self.state.style = Style::default();
                self.state.hidden = false;
            }
            "b" => self.state.style.bold = enabled,
            "i" => self.state.style.italic = enabled,
            "ul" => self.state.style.underline = enabled,
            "ulnone" => self.state.style.underline = false,
            "strike" => self.state.style.strike = enabled,
            "fs" => {
                self.state.style.half_points =
                    u16::try_from(n?).ok().filter(|v| (2..=1024).contains(v))
            }
            "cf" => self.state.style.color = self.colors.get(n? as usize).copied().flatten(),
            "highlight" | "cb" => {
                self.state.style.background = self.colors.get(n? as usize).copied().flatten()
            }
            "uc" => self.state.fallback = u8::try_from(n?).ok()? as usize,
            "u" => {
                let unit = n.filter(|n| (-32768..=65535).contains(n))?;
                self.skip_chars = 0;
                self.symbol(unit as u16);
                self.skip_chars = self.state.fallback;
            }
            "line" | "par" | "row" => self.symbol(10),
            "tab" | "cell" => self.symbol(9),
            "emdash" => self.symbol(0x2014),
            "endash" => self.symbol(0x2013),
            "bullet" => self.symbol(0x2022),
            "lquote" => self.symbol(0x2018),
            "rquote" => self.symbol(0x2019),
            "ldblquote" => self.symbol(0x201c),
            "rdblquote" => self.symbol(0x201d),
            _ => {}
        }
        Some(())
    }
}

pub(super) fn read(input: &[u8]) -> Option<Runs> {
    if input.len() > MAX_RICH_BYTES {
        return None;
    }
    let input = input.strip_suffix(&[0]).unwrap_or(input).trim_ascii();
    if !input.starts_with(br"{\rtf1") || input.get(6)?.is_ascii_digit() {
        return None;
    }
    let mut reader = Reader {
        state: State {
            style: Style::default(),
            skip: false,
            hidden: false,
            table: false,
            fallback: 1,
            encoding: WINDOWS_1252,
        },
        pending: Vec::new(),
        runs: Runs::default(),
        skip_chars: 0,
        colors: Vec::new(),
        color: None,
    };
    let mut stack = Vec::new();
    let mut i = 0;
    while i < input.len() {
        let b = input[i];
        i += 1;
        match b {
            b'{' | b'}' => {
                reader.flush()?;
                reader.skip_chars = 0;
                if b == b'{' {
                    if stack.len() == MAX_DEPTH {
                        return None;
                    }
                    stack.push(reader.state);
                } else {
                    reader.state = stack.pop()?;
                    if stack.is_empty() && i != input.len() {
                        return None;
                    }
                }
            }
            b'\r' | b'\n' => {}
            b'\\' => {
                let next = *input.get(i)?;
                i += 1;
                match next {
                    b'\\' | b'{' | b'}' => reader.byte(next)?,
                    b'\'' => {
                        let digits = std::str::from_utf8(input.get(i..i + 2)?).ok()?;
                        reader.byte(u8::from_str_radix(digits, 16).ok()?)?;
                        i += 2;
                    }
                    b'a'..=b'z' | b'A'..=b'Z' => {
                        reader.flush()?;
                        let start = i - 1;
                        while input.get(i).is_some_and(u8::is_ascii_alphabetic) {
                            i += 1;
                        }
                        if i - start > 64 {
                            return None;
                        }
                        let word = std::str::from_utf8(&input[start..i]).ok()?;
                        let number = i;
                        if input.get(i) == Some(&b'-') {
                            i += 1;
                        }
                        while input.get(i).is_some_and(u8::is_ascii_digit) {
                            i += 1;
                        }
                        let n = if i > number {
                            Some(std::str::from_utf8(&input[number..i]).ok()?.parse().ok()?)
                        } else {
                            None
                        };
                        if input.get(i) == Some(&b' ') {
                            i += 1;
                        }
                        if word == "bin" {
                            i = i.checked_add(usize::try_from(n?).ok()?)?;
                            if i > input.len() {
                                return None;
                            }
                        } else {
                            reader.control(word, n)?;
                        }
                    }
                    _ => {
                        reader.flush()?;
                        match next {
                            b'*' => reader.state.skip = true,
                            b'~' => reader.symbol(0xa0),
                            b'_' => reader.symbol(0x2011),
                            b'\r' | b'\n' => reader.symbol(10),
                            _ => {}
                        }
                    }
                }
            }
            _ => reader.byte(b)?,
        }
    }
    stack.is_empty().then_some(reader.runs)
}

pub(super) fn write(runs: &Runs) -> Option<Vec<u8>> {
    let mut colors = Vec::new();
    for (_, s) in &runs.starts {
        for color in [s.color, s.background].into_iter().flatten() {
            if colors.len() < 255 && !colors.contains(&color) {
                colors.push(color);
            }
        }
    }
    let mut rtf = String::from(r"{\rtf1\ansi\ansicpg1252\uc1{\colortbl;");
    for [r, g, b] in &colors {
        write!(rtf, r"\red{r}\green{g}\blue{b};").ok()?;
    }
    rtf.push('}');
    for (s, units) in runs.parts() {
        rtf.push('{');
        for (enabled, word) in [
            (s.bold, r"\b"),
            (s.italic, r"\i"),
            (s.underline, r"\ul"),
            (s.strike, r"\strike"),
        ] {
            if enabled {
                rtf.push_str(word);
            }
        }
        if let Some(index) = colors.iter().position(|c| Some(*c) == s.color) {
            write!(rtf, r"\cf{}", index + 1).ok()?;
        }
        if let Some(index) = colors.iter().position(|c| Some(*c) == s.background) {
            write!(rtf, r"\highlight{}", index + 1).ok()?;
        }
        if let Some(size) = s.half_points {
            write!(rtf, r"\fs{size}").ok()?;
        }
        if !rtf.ends_with('{') {
            rtf.push(' ');
        }
        for &u in units {
            match u {
                10 => rtf.push_str(r"\line "),
                9 => rtf.push_str(r"\tab "),
                92 | 123 | 125 => {
                    rtf.push('\\');
                    rtf.push(u as u8 as char);
                }
                32..=126 => rtf.push(u as u8 as char),
                _ => write!(rtf, r"\u{}?", u as i16).ok()?,
            }
        }
        rtf.push('}');
    }
    rtf.push('}');
    Some(rtf.into_bytes())
}
