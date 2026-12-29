//! Format checks shared by the Windows OCR pipeline and macOS Vision.
use std::ops::Range;

pub(crate) const MAX_CANDIDATES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SensitiveKind {
    Email,
    Phone,
    NationalId,
}

pub(crate) fn classify_line(text: &str) -> Option<Vec<(SensitiveKind, Range<usize>)>> {
    let bytes = text.as_bytes();
    let mut formats = Vec::new();
    let mut cursor = 0;
    while cursor < bytes.len() {
        if email_byte(bytes[cursor]) {
            let start = cursor;
            while cursor < bytes.len() && email_byte(bytes[cursor]) {
                cursor += 1;
            }
            if valid_email(&text[start..cursor]) {
                formats.push((SensitiveKind::Email, start..cursor));
            }
        } else {
            cursor += 1;
        }
        if formats.len() > MAX_CANDIDATES {
            return None;
        }
    }
    cursor = 0;
    while cursor < bytes.len() {
        if bytes[cursor].is_ascii_digit() || bytes[cursor] == b'+' || bytes[cursor] == b'(' {
            let start = cursor;
            while cursor < bytes.len() && phone_byte(bytes[cursor]) {
                cursor += 1;
            }
            let end = text[start..cursor].trim_end_matches(' ').len() + start;
            let value = &text[start..end];
            let isolated = (start == 0 || !token_neighbor(bytes[start - 1]))
                && (end == bytes.len() || !token_neighbor(bytes[end]));
            if isolated && valid_phone(value, phone_label(&text[..start])) {
                formats.push((SensitiveKind::Phone, start..end));
            }
        } else {
            cursor += 1;
        }
        if formats.len() > MAX_CANDIDATES {
            return None;
        }
    }
    cursor = 0;
    while cursor < bytes.len() {
        if bytes[cursor].is_ascii_alphanumeric() {
            let start = cursor;
            while cursor < bytes.len() && bytes[cursor].is_ascii_alphanumeric() {
                cursor += 1;
            }
            if valid_national_id(&text[start..cursor]) {
                formats.push((SensitiveKind::NationalId, start..cursor));
            }
        } else {
            cursor += 1;
        }
        if formats.len() > MAX_CANDIDATES {
            return None;
        }
    }
    formats.sort_by_key(|(_, range)| (range.start, range.end));
    // 任何重叠格式都拒绝，而不是把一个数字片段重复作为不同类型遮盖。
    let overlapping: Vec<_> = formats
        .windows(2)
        .filter(|pair| pair[0].1.end > pair[1].1.start)
        .flat_map(|pair| [pair[0].1.clone(), pair[1].1.clone()])
        .collect();
    formats.retain(|(_, range)| !overlapping.contains(range));
    Some(formats)
}

fn email_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"._%+-@".contains(&byte)
}
fn valid_email(value: &str) -> bool {
    if value.len() > 254 {
        return false;
    }
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    if local.is_empty()
        || local.len() > 64
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || !local
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._%+-".contains(&byte))
    {
        return false;
    }
    let labels: Vec<_> = domain.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
        && labels.last().is_some_and(|label| {
            label.len() >= 2 && label.bytes().all(|byte| byte.is_ascii_alphabetic())
        })
}
fn phone_byte(byte: u8) -> bool {
    byte.is_ascii_digit() || b" +-()".contains(&byte)
}
fn token_neighbor(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"._@+".contains(&byte)
}
fn phone_label(prefix: &str) -> bool {
    let trimmed =
        prefix.trim_end_matches(|ch: char| ch.is_whitespace() || matches!(ch, ':' | '：'));
    if prefix.len() - trimmed.len() > 24 {
        return false;
    }
    if trimmed.ends_with("电话") || trimmed.ends_with("手机") {
        return true;
    }
    let ascii = trimmed.as_bytes();
    [b"phone".as_slice(), b"tel".as_slice()]
        .iter()
        .any(|label| {
            ascii.len() >= label.len()
                && ascii[ascii.len() - label.len()..].eq_ignore_ascii_case(label)
                && (ascii.len() == label.len()
                    || !ascii[ascii.len() - label.len() - 1].is_ascii_alphanumeric())
        })
}
fn valid_phone(value: &str, labeled: bool) -> bool {
    if value.is_empty()
        || value.len() > 40
        || !value.as_bytes().last().is_some_and(u8::is_ascii_digit)
    {
        return false;
    }
    if let Some(local) = value.strip_prefix("+86") {
        // 国家前缀后的分隔只消费一次，不以 filter(digit) 掩盖错误分隔。
        let local = local.strip_prefix([' ', '-']).unwrap_or(local);
        return valid_mobile_format(local);
    }
    labeled && (valid_mobile_format(value) || valid_landline_format(value))
}
fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}
fn valid_mobile_format(value: &str) -> bool {
    let compact = if digits(value) {
        value.to_owned()
    } else {
        let separator = if value.contains('-') { '-' } else { ' ' };
        let groups: Vec<_> = value.split(separator).collect();
        if groups.len() != 3
            || groups.iter().map(|group| group.len()).collect::<Vec<_>>() != [3, 4, 4]
            || !groups.iter().all(|group| digits(group))
        {
            return false;
        }
        groups.concat()
    };
    let bytes = compact.as_bytes();
    bytes.len() == 11 && bytes[0] == b'1' && (b'3'..=b'9').contains(&bytes[1])
}
fn valid_area_code(value: &str) -> bool {
    digits(value)
        && ((value.len() == 3 && (value == "010" || value.starts_with("02")))
            || (value.len() == 4
                && value.as_bytes()[0] == b'0'
                && (b'3'..=b'9').contains(&value.as_bytes()[1])))
}
fn valid_landline_format(value: &str) -> bool {
    let (area, subscriber) = if let Some(parenthesized) = value.strip_prefix('(') {
        let Some((area, subscriber)) = parenthesized.split_once(')') else {
            return false;
        };
        (
            area,
            subscriber.strip_prefix([' ', '-']).unwrap_or(subscriber),
        )
    } else if digits(value) {
        let area_bytes = if value.starts_with("010") || value.starts_with("02") {
            3
        } else {
            4
        };
        if value.len() < area_bytes {
            return false;
        }
        value.split_at(area_bytes)
    } else {
        let Some((area, subscriber)) = value.split_once([' ', '-']) else {
            return false;
        };
        (area, subscriber)
    };
    valid_area_code(area) && (7..=8).contains(&subscriber.len()) && digits(subscriber)
}
pub(crate) fn valid_national_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 18
        || !bytes[..17].iter().all(u8::is_ascii_digit)
        || !(bytes[17].is_ascii_digit() || matches!(bytes[17], b'x' | b'X'))
    {
        return false;
    }
    let province = (bytes[0] - b'0') * 10 + bytes[1] - b'0';
    if !matches!(province, 11..=15 | 21..=23 | 31..=37 | 41..=46 | 50..=54 | 61..=65)
        || &bytes[2..4] == b"00"
        || &bytes[4..6] == b"00"
        || &bytes[14..17] == b"000"
    {
        return false;
    }
    let number = |range: Range<usize>| {
        bytes[range]
            .iter()
            .fold(0u32, |number, byte| number * 10 + u32::from(byte - b'0'))
    };
    let (year, month, day) = (number(6..10), number(10..12), number(12..14));
    if !(1900..=2099).contains(&year) || !(1..=12).contains(&month) {
        return false;
    }
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day == 0 || day > days {
        return false;
    }
    let weights = [7u32, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    let sum: u32 = bytes[..17]
        .iter()
        .zip(weights)
        .map(|(digit, weight)| u32::from(digit - b'0') * weight)
        .sum();
    bytes[17].to_ascii_uppercase() == b"10X98765432"[(sum % 11) as usize]
}
