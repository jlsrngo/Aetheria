//! Minimal zero-dependency JSON parser for glTF 2.0 assets.
use std::collections::BTreeMap;

// ─────────────────────────────────────────────────────────────────────────────
// Minimal Zero-Dep JSON Parser (for glTF 2.0 `.glb`)
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Debug)]
pub enum JVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(BTreeMap<String, JVal>),
}

impl JVal {
    pub fn get(&self, k: &str) -> Option<&JVal> {
        match self {
            JVal::Obj(m) => m.get(k),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            JVal::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_f32(&self) -> Option<f32> {
        match self {
            JVal::Num(n) => Some(*n as f32),
            _ => None,
        }
    }
    pub fn as_usize(&self) -> Option<usize> {
        match self {
            JVal::Num(n) => Some(*n as usize),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            JVal::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[JVal]> {
        match self {
            JVal::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_vec3(&self) -> Option<[f32; 3]> {
        let a = self.as_arr()?;
        if a.len() >= 3 {
            Some([a[0].as_f32()?, a[1].as_f32()?, a[2].as_f32()?])
        } else {
            None
        }
    }
}

pub fn parse_json(src: &str) -> Result<JVal, String> {
    let b = src.as_bytes();
    let mut i = 0usize;
    let v = j_val(b, &mut i)?;
    Ok(v)
}

fn j_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b'\r' | b'\n') {
        *i += 1;
    }
}

fn j_str(b: &[u8], i: &mut usize) -> Result<String, String> {
    if *i >= b.len() || b[*i] != b'"' {
        return Err("json: expected string".into());
    }
    *i += 1;
    let mut s = String::new();
    while *i < b.len() {
        let c = b[*i];
        *i += 1;
        if c == b'"' {
            return Ok(s);
        }
        if c == b'\\' && *i < b.len() {
            let e = b[*i];
            *i += 1;
            match e {
                b'"' => s.push('"'),
                b'\\' => s.push('\\'),
                b'/' => s.push('/'),
                b'n' => s.push('\n'),
                b'r' => s.push('\r'),
                b't' => s.push('\t'),
                b'u' if *i + 4 <= b.len() => {
                    if let Ok(hex) = std::str::from_utf8(&b[*i..*i + 4]) {
                        if let Ok(cp) = u32::from_str_radix(hex, 16) {
                            if let Some(ch) = char::from_u32(cp) {
                                s.push(ch);
                            }
                        }
                    }
                    *i += 4;
                }
                _ => s.push(e as char),
            }
        } else {
            s.push(c as char);
        }
    }
    Err("json: unterminated string".into())
}

fn j_val(b: &[u8], i: &mut usize) -> Result<JVal, String> {
    j_ws(b, i);
    if *i >= b.len() {
        return Err("json: unexpected EOF".into());
    }
    match b[*i] {
        b'"' => Ok(JVal::Str(j_str(b, i)?)),
        b'{' => {
            *i += 1;
            let mut m = BTreeMap::new();
            j_ws(b, i);
            if *i < b.len() && b[*i] == b'}' {
                *i += 1;
                return Ok(JVal::Obj(m));
            }
            loop {
                j_ws(b, i);
                let k = j_str(b, i)?;
                j_ws(b, i);
                if *i >= b.len() || b[*i] != b':' {
                    return Err("json: expected ':'".into());
                }
                *i += 1;
                let v = j_val(b, i)?;
                m.insert(k, v);
                j_ws(b, i);
                if *i < b.len() && b[*i] == b',' {
                    *i += 1;
                    continue;
                }
                if *i < b.len() && b[*i] == b'}' {
                    *i += 1;
                    break;
                }
                return Err("json: expected ',' or '}'".into());
            }
            Ok(JVal::Obj(m))
        }
        b'[' => {
            *i += 1;
            let mut a = Vec::new();
            j_ws(b, i);
            if *i < b.len() && b[*i] == b']' {
                *i += 1;
                return Ok(JVal::Arr(a));
            }
            loop {
                a.push(j_val(b, i)?);
                j_ws(b, i);
                if *i < b.len() && b[*i] == b',' {
                    *i += 1;
                    continue;
                }
                if *i < b.len() && b[*i] == b']' {
                    *i += 1;
                    break;
                }
                return Err("json: expected ',' or ']'".into());
            }
            Ok(JVal::Arr(a))
        }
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
            while *i < b.len() && matches!(b[*i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                *i += 1;
            }
            let s = std::str::from_utf8(&b[start..*i]).map_err(|_| "json: utf8 num")?;
            let n: f64 = s.parse().map_err(|_| format!("json: bad number '{s}'"))?;
            Ok(JVal::Num(n))
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// glTF 2.0 `.glb` Loader (Forma + Hullyeah + Standard glTF 2.0 KHR)
// ─────────────────────────────────────────────────────────────────────────────
