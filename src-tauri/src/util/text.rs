

#[inline]
pub fn py_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{001c}'..='\u{001f}')
}


const ND_STARTS: [u32; 68] = [
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6,
    0x0B66, 0x0BE6, 0x0C66, 0x0CE6, 0x0D66, 0x0DE6, 0x0E50, 0x0ED0,
    0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80,
    0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900,
    0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10, 0x104A0, 0x10D30, 0x11066,
    0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0, 0x11650, 0x116C0,
    0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x11F50, 0x16A60,
    0x16AC0, 0x16B50, 0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140,
    0x1E2F0, 0x1E4F0, 0x1E950, 0x1FBF0,
];


#[inline]
pub fn py_digit(c: char) -> Option<u32> {
    let cp = c as u32;
    if cp < 0x30 {
        return None;
    }
    let mut lo = 0usize;
    let mut hi = ND_STARTS.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        let start = ND_STARTS[mid];
        if cp < start {
            hi = mid;
        } else if cp >= start + 10 {
            lo = mid + 1;
        } else {
            return Some(cp - start);
        }
    }
    None
}


#[inline]
pub fn skip_space(chars: &[char], index: &mut usize) {
    while *index < chars.len() && py_space(chars[*index]) {
        *index += 1;
    }
}


pub fn py_u64(chars: &[char], start: usize) -> Option<(u64, usize)> {
    let mut index = start;
    let mut value: u64 = 0;
    while index < chars.len() {
        match py_digit(chars[index]) {
            Some(digit) => {
                value = value.checked_mul(10)?.checked_add(digit as u64)?;
                index += 1;
            }
            None => break,
        }
    }
    if index == start {
        None
    } else {
        Some((value, index))
    }
}


pub fn py_exact_digits(chars: &[char], start: usize, count: usize) -> Option<(String, usize)> {
    let end = start.checked_add(count)?;
    if end > chars.len() {
        return None;
    }
    let mut out = String::with_capacity(count);
    for index in start..end {
        let digit = py_digit(chars[index])?;
        out.push((b'0' + digit as u8) as char);
    }
    Some((out, end))
}


pub fn starts_with_ascii_ci(chars: &[char], position: usize, literal: &str) -> bool {
    let bytes = literal.as_bytes();
    if position + bytes.len() > chars.len() {
        return false;
    }
    for (offset, byte) in bytes.iter().enumerate() {
        let ch = chars[position + offset];
        if ch as u32 > 0x7f || ch.to_ascii_lowercase() != (*byte as char).to_ascii_lowercase() {
            return false;
        }
    }
    true
}


pub fn starts_with_ascii(chars: &[char], position: usize, literal: &str) -> bool {
    let bytes = literal.as_bytes();
    if position + bytes.len() > chars.len() {
        return false;
    }
    bytes
        .iter()
        .enumerate()
        .all(|(offset, byte)| chars[position + offset] == *byte as char)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn py_space_covers_python_extra_info_separators() {
        for c in [' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}',
                  '\u{001c}', '\u{001d}', '\u{001e}', '\u{001f}', '\u{00a0}', '\u{0085}'] {
            assert!(py_space(c), "{:?} 必须是 Python \\s", c);
        }
        assert!(!py_space('x'));
        assert!(!py_space('\u{200b}'));
    }

    #[test]
    fn py_digit_matches_python_nd_across_scripts() {
        assert_eq!(py_digit('0'), Some(0));
        assert_eq!(py_digit('9'), Some(9));
        assert_eq!(py_digit('٩'), Some(9));
        assert_eq!(py_digit('９'), Some(9));
        assert_eq!(py_digit('३'), Some(3));
        assert_eq!(py_digit('①'), None);
        assert_eq!(py_digit('½'), None);
    }

    #[test]
    fn py_u64_mixed_scripts_and_overflow() {
        let chars: Vec<char> = "1٩２".chars().collect();
        assert_eq!(py_u64(&chars, 0), Some((192, 3)));
        let chars: Vec<char> = "18446744073709551616".chars().collect();
        assert_eq!(py_u64(&chars, 0), None, "u64 溢出必须 None");
        let chars: Vec<char> = "abc".chars().collect();
        assert_eq!(py_u64(&chars, 0), None);
    }

    #[test]
    fn py_exact_digits_normalizes_to_ascii() {
        let chars: Vec<char> = "１２３４５６７٩windows".chars().collect();
        assert_eq!(
            py_exact_digits(&chars, 0, 8),
            Some(("12345679".to_string(), 8))
        );
        assert_eq!(py_exact_digits(&chars, 0, 9), None, "混入了 w 不是数字");
    }

    #[test]
    fn ascii_matchers_are_case_aware() {
        let chars: Vec<char> = "BYTES-bytes".chars().collect();
        assert!(starts_with_ascii_ci(&chars, 0, "bytes"));
        assert!(starts_with_ascii_ci(&chars, 6, "bytes"));
        assert!(!starts_with_ascii(&chars, 0, "bytes"));
        assert!(starts_with_ascii(&chars, 6, "bytes"));
        assert!(!starts_with_ascii_ci(&chars, 0, "bytesx"));
    }
}
