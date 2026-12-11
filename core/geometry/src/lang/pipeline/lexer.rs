//! Argument-name bookkeeping, token kinds, and the source tokenizer.
use super::prelude::*;
use super::*;

#[derive(Default)]
pub(crate) struct ArgNames {
    pub(crate) pos: Vec<Option<String>>,
    pub(crate) kw: HashMap<String, String>,
}

pub(crate) type ParsedCallArgs = (Vec<Val>, HashMap<String, Val>, ArgNames);

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tok {
    Ident(String),
    Num(f64),
    Str(String),
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Eq,
    Pipe,
    Plus,
    Minus,
    Star,
    Percent,
    Slash,
    Newline,
    Eof,
}

impl Tok {
    pub(crate) fn describe(&self) -> String {
        match self {
            Tok::Ident(s) => format!("identifier '{s}'"),
            Tok::Num(v) => format!("number '{v}'"),
            Tok::Str(s) => format!("string \"{s}\""),
            Tok::LParen => "'('".into(),
            Tok::RParen => "')'".into(),
            Tok::LBracket => "'['".into(),
            Tok::RBracket => "']'".into(),
            Tok::Comma => "','".into(),
            Tok::Eq => "'='".into(),
            Tok::Pipe => "'|'".into(),
            Tok::Plus => "'+'".into(),
            Tok::Minus => "'-'".into(),
            Tok::Star => "'*'".into(),
            Tok::Percent => "'%'".into(),
            Tok::Slash => "'/'".into(),
            Tok::Newline => "end of line".into(),
            Tok::Eof => "end of input".into(),
        }
    }
}

pub(crate) fn tokenize(src: &str) -> Result<Vec<(Tok, usize)>, String> {
    let mut out = Vec::new();
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut line = 1usize;
    let mut depth = 0i32;

    while i < chars.len() {
        let c = chars[i];
        if c == ' ' || c == '\t' || c == '\r' {
            i += 1;
            continue;
        }
        if c == '\\' && i + 1 < chars.len() && chars[i + 1] == '\n' {
            i += 2;
            line += 1;
            continue;
        }
        if c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '\n' {
            line += 1;
            i += 1;
            if depth == 0 {
                // Consume the entire contiguous run of whitespace/newlines/comments in O(N) total
                // time; if the next real character is '|', suppress the newline (multi-line pipe).
                while i < chars.len() {
                    if chars[i] == '\n' {
                        line += 1;
                        i += 1;
                    } else if chars[i] == ' ' || chars[i] == '\t' || chars[i] == '\r' {
                        i += 1;
                    } else if chars[i] == '#' {
                        while i < chars.len() && chars[i] != '\n' {
                            i += 1;
                        }
                    } else {
                        break;
                    }
                }
                if i < chars.len() && chars[i] == '|' {
                    continue;
                }
                out.push((Tok::Newline, line));
            }
            continue;
        }
        match c {
            '(' => {
                depth += 1;
                out.push((Tok::LParen, line));
                i += 1;
            }
            ')' => {
                depth -= 1;
                out.push((Tok::RParen, line));
                i += 1;
            }
            '[' => {
                depth += 1;
                out.push((Tok::LBracket, line));
                i += 1;
            }
            ']' => {
                depth -= 1;
                out.push((Tok::RBracket, line));
                i += 1;
            }
            ',' => {
                out.push((Tok::Comma, line));
                i += 1;
            }
            '=' => {
                out.push((Tok::Eq, line));
                i += 1;
            }
            '|' => {
                out.push((Tok::Pipe, line));
                i += 1;
            }
            '+' => {
                out.push((Tok::Plus, line));
                i += 1;
            }
            '-' => {
                out.push((Tok::Minus, line));
                i += 1;
            }
            '*' => {
                out.push((Tok::Star, line));
                i += 1;
            }
            '/' => {
                out.push((Tok::Slash, line));
                i += 1;
            }
            '%' => {
                out.push((Tok::Percent, line));
                i += 1;
            }
            ';' => {
                out.push((Tok::Newline, line));
                i += 1;
            }
            '"' | '\'' => {
                let q = c;
                i += 1;
                let mut s = String::new();
                while i < chars.len() && chars[i] != q {
                    s.push(chars[i]);
                    i += 1;
                }
                if i >= chars.len() {
                    return Err(format!("line {line}: unterminated string literal"));
                }
                i += 1;
                out.push((Tok::Str(s), line));
            }
            c if c.is_ascii_digit()
                || (c == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit()) =>
            {
                let start = i;
                while i < chars.len()
                    && (chars[i].is_ascii_digit()
                        || chars[i] == '.'
                        || chars[i] == 'e'
                        || chars[i] == 'E'
                        || ((chars[i] == '+' || chars[i] == '-')
                            && i > start
                            && (chars[i - 1] == 'e' || chars[i - 1] == 'E')))
                {
                    i += 1;
                }
                let s: String = chars[start..i].iter().collect();
                let v: f64 = s
                    .parse()
                    .map_err(|_| format!("line {line}: invalid number '{s}'"))?;
                // `1e999` parses fine but overflows to inf, which would leak into geometry and exports.
                if !v.is_finite() {
                    return Err(format!(
                        "line {line}: non-finite number '{s}' (out of range)"
                    ));
                }
                out.push((Tok::Num(v), line));
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let s: String = chars[start..i].iter().collect();
                out.push((Tok::Ident(s), line));
            }
            _ => return Err(format!("line {line}: unexpected character '{c}'")),
        }
    }
    out.push((Tok::Eof, line));
    Ok(out)
}
