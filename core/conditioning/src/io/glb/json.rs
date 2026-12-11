//! Minimal zero-dependency JSON value/parser used by the GLB reader.

use std::collections::BTreeMap;
use std::fmt::Write as _;
pub(super) fn json_escape_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// --- Minimal zero-dependency JSON parser for GLB chunk reading ---
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(super) enum JVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(BTreeMap<String, JVal>),
}

impl JVal {
    pub(super) fn get(&self, k: &str) -> Option<&JVal> {
        match self {
            JVal::Obj(m) => m.get(k),
            _ => None,
        }
    }
    pub(super) fn as_arr(&self) -> Option<&[JVal]> {
        match self {
            JVal::Arr(v) => Some(v),
            _ => None,
        }
    }
    pub(super) fn as_str(&self) -> Option<&str> {
        match self {
            JVal::Str(s) => Some(s),
            _ => None,
        }
    }
    pub(super) fn as_f64(&self) -> Option<f64> {
        match self {
            JVal::Num(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }
    pub(super) fn as_usize(&self) -> Option<usize> {
        match self {
            JVal::Num(n) if *n >= 0.0 && n.is_finite() => Some(*n as usize),
            _ => None,
        }
    }
}

pub(super) fn parse_json(s: &str) -> Result<JVal, String> {
    let b = s.as_bytes();
    let mut i = 0;
    parse_jval(b, &mut i, 0)
}

pub(super) fn skip_jws(b: &[u8], i: &mut usize) {
    while *i < b.len() && matches!(b[*i], b' ' | b'\n' | b'\r' | b'\t') {
        *i += 1;
    }
}

pub(super) fn parse_jval(b: &[u8], i: &mut usize, depth: usize) -> Result<JVal, String> {
    if depth > 64 {
        return Err("GLB JSON nesting limit exceeded".into());
    }
    skip_jws(b, i);
    if *i >= b.len() {
        return Err("unexpected EOF in GLB JSON".into());
    }
    match b[*i] {
        b'{' => {
            *i += 1;
            let mut m = BTreeMap::new();
            loop {
                skip_jws(b, i);
                if *i >= b.len() {
                    return Err("unterminated object in GLB JSON".into());
                }
                if b[*i] == b'}' {
                    *i += 1;
                    return Ok(JVal::Obj(m));
                }
                let k = parse_jstr(b, i)?;
                skip_jws(b, i);
                if *i < b.len() && b[*i] == b':' {
                    *i += 1;
                } else {
                    return Err("expected ':' in GLB JSON".into());
                }
                let v = parse_jval(b, i, depth + 1)?;
                m.insert(k, v);
                skip_jws(b, i);
                if *i < b.len() && b[*i] == b',' {
                    *i += 1;
                }
            }
        }
        b'[' => {
            *i += 1;
            let mut arr = Vec::new();
            loop {
                skip_jws(b, i);
                if *i >= b.len() {
                    return Err("unterminated array in GLB JSON".into());
                }
                if b[*i] == b']' {
                    *i += 1;
                    return Ok(JVal::Arr(arr));
                }
                arr.push(parse_jval(b, i, depth + 1)?);
                skip_jws(b, i);
                if *i < b.len() && b[*i] == b',' {
                    *i += 1;
                }
            }
        }
        b'"' => Ok(JVal::Str(parse_jstr(b, i)?)),
        b't' if b[*i..].starts_with(b"true") => {
            *i += 4;
            Ok(JVal::Bool(true))
        }
        b'f' if b[*i..].starts_with(b"false") => {
            *i += 5;
            Ok(JVal::Bool(false))
        }
        b'n' if b[*i..].starts_with(b"null") => {
            *i += 4;
            Ok(JVal::Null)
        }
        _ => {
            let start = *i;
            while *i < b.len() && matches!(b[*i], b'-' | b'+' | b'0'..=b'9' | b'.' | b'e' | b'E') {
                *i += 1;
            }
            if *i == start {
                return Err("unexpected token in GLB JSON".into());
            }
            let n: f64 = std::str::from_utf8(&b[start..*i])
                .unwrap_or("0")
                .parse()
                .map_err(|_| "bad number in GLB JSON")?;
            Ok(JVal::Num(n))
        }
    }
}

pub(super) fn parse_jstr(b: &[u8], i: &mut usize) -> Result<String, String> {
    if *i >= b.len() || b[*i] != b'"' {
        return Err("expected string in GLB JSON".into());
    }
    *i += 1;
    let mut out = String::new();
    while *i < b.len() {
        let c = b[*i];
        *i += 1;
        if c == b'"' {
            return Ok(out);
        }
        if c == b'\\' && *i < b.len() {
            let esc = b[*i];
            *i += 1;
            match esc {
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'b' => out.push('\x08'),
                b'f' => out.push('\x0C'),
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'u' if *i + 4 <= b.len() => {
                    if let Ok(hex) = std::str::from_utf8(&b[*i..*i + 4]) {
                        if let Ok(cp) = u32::from_str_radix(hex, 16) {
                            if let Some(ch) = char::from_u32(cp) {
                                out.push(ch);
                            }
                        }
                    }
                    *i += 4;
                }
                _ => out.push(esc as char),
            }
        } else {
            out.push(c as char);
        }
    }
    Err("unterminated string in GLB JSON".into())
}
