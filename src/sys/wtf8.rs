//! Windows names are 16-bit units that need not be valid text. They are kept as WTF-8: normal
//! UTF-8, where half of a surrogate pair is allowed and survives the way there and back.

pub fn encode(units: impl IntoIterator<Item = u16>, out: &mut Vec<u8>) {
    let mut it = units.into_iter().peekable();
    while let Some(u) = it.next() {
        let mut c = u32::from(u);
        if c < 0x80 {
            out.push(u as u8);
            continue;
        }
        if (0xD800..0xDC00).contains(&c)
            && let Some(low) = it.next_if(|n| (0xDC00..0xE000).contains(n))
        {
            c = 0x10000 + ((c - 0xD800) << 10 | (u32::from(low) - 0xDC00));
        }
        let tail = |shift: u32| 0x80 | (c >> shift & 0x3F) as u8;
        match c {
            0..0x800 => out.extend([0xC0 | (c >> 6) as u8, tail(0)]),
            0x800..0x10000 => out.extend([0xE0 | (c >> 12) as u8, tail(6), tail(0)]),
            _ => out.extend([0xF0 | (c >> 18) as u8, tail(12), tail(6), tail(0)]),
        }
    }
}

/// Bytes that are not WTF-8 become U+FFFD.
pub fn decode(bytes: &[u8]) -> Vec<u16> {
    let mut out = Vec::with_capacity(bytes.len() + 1);
    let mut rest = bytes;
    while let Some(&b) = rest.first() {
        let (len, lead, least) = match b {
            0..0x80 => (1, b, 0),
            0xC0..0xE0 => (2, b & 0x1F, 0x80),
            0xE0..0xF0 => (3, b & 0x0F, 0x800),
            0xF0..0xF8 => (4, b & 0x07, 0x10000),
            _ => (0, 0, 0),
        };
        let c = rest
            .get(1..len)
            .filter(|t| t.iter().all(|x| x & 0xC0 == 0x80))
            .map(|t| t.iter().fold(u32::from(lead), |c, x| c << 6 | u32::from(x & 0x3F)));
        match c.filter(|c| *c >= least && *c <= 0x10FFFF) {
            Some(c) if c >= 0x10000 => {
                out.extend([0xD800 + ((c - 0x10000) >> 10) as u16, 0xDC00 + ((c - 0x10000) & 0x3FF) as u16]);
                rest = &rest[len..];
            }
            Some(c) => {
                out.push(c as u16);
                rest = &rest[len..];
            }
            None => {
                out.push(0xFFFD);
                rest = &rest[1..];
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(units: &[u16]) -> Vec<u8> {
        let mut out = Vec::new();
        encode(units.iter().copied(), &mut out);
        out
    }

    #[test]
    fn valid_text_is_plain_utf8() {
        for s in ["", "a.txt", "ملف جديد", "日本語 🌳", "é\u{7FF}\u{800}\u{FFFF}\u{10000}\u{10FFFF}"] {
            let units: Vec<u16> = s.encode_utf16().collect();
            assert_eq!(bytes(&units), s.as_bytes());
            assert_eq!(decode(s.as_bytes()), units);
        }
    }

    #[test]
    fn every_unit_survives_the_way_back() {
        for u in 0..=u16::MAX {
            let units = [u, b'x'.into(), u];
            assert_eq!(decode(&bytes(&units)), units);
        }
        assert_eq!(decode(&bytes(&[0xDC00, 0xD800, 0xD83C, 0xDF33])), [0xDC00, 0xD800, 0xD83C, 0xDF33]);
    }

    #[test]
    fn damaged_bytes_do_not_panic() {
        assert_eq!(decode(b"a\xFFb"), [97, 0xFFFD, 98]);
        assert_eq!(decode(b"\xC0\x80"), [0xFFFD, 0xFFFD]); // too long a form of zero
        assert_eq!(decode(b"\xE2\x82"), [0xFFFD, 0xFFFD]);
        assert_eq!(decode(b"\xF7\xBF\xBF\xBF").len(), 4);
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                decode(&[a, b, a, b]);
            }
        }
    }
}
