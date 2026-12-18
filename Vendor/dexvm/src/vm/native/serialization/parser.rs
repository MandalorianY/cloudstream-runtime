//! JSON tokenization, nesting limits, and lenient parsing options.

use super::*;

/// Parses a JSON document into a [`JsonVal`] tree.
pub(crate) fn parse_json(text: &str) -> Result<JsonVal, String> {
    parse_json_options(text, false, false)
}
pub(super) fn parse_json_options(
    text: &str,
    lenient: bool,
    trailing_comma: bool,
) -> Result<JsonVal, String> {
    if text.len() > 8 * 1024 * 1024 {
        return Err("JSON size limit".into());
    }
    let mut p = Parser {
        b: text.as_bytes(),
        i: 0,
        lenient,
        trailing_comma,
        depth: 0,
        nodes: 0,
    };
    p.skip_ws();
    let v = p.value()?;
    p.skip_ws();
    if p.i < p.b.len() {
        return Err(format!("trailing data at byte {}", p.i));
    }
    Ok(v)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    lenient: bool,
    trailing_comma: bool,
    depth: usize,
    nodes: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let c = self.peek();
        if c.is_some() {
            self.i += 1;
        }
        c
    }

    fn expect(&mut self, c: u8) -> Result<(), String> {
        match self.next() {
            Some(x) if x == c => Ok(()),
            other => Err(format!("expected {c:?} at byte {} got {other:?}", self.i)),
        }
    }

    fn value(&mut self) -> Result<JsonVal, String> {
        self.skip_ws();
        self.nodes += 1;
        if self.depth >= 128 || self.nodes > 100_000 {
            return Err("JSON structure limit".into());
        }
        self.depth += 1;
        let result = match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => self.string().map(JsonVal::Str),
            Some(_) if self.lenient => self.unquoted_value(),
            Some(b't') => self.literal("true").map(|_| JsonVal::Bool(true)),
            Some(b'f') => self.literal("false").map(|_| JsonVal::Bool(false)),
            Some(b'n') => self.literal("null").map(|_| JsonVal::Null),
            Some(c) if c == b'-' || c.is_ascii_digit() => self.number(),
            other => Err(format!("unexpected token {other:?} at byte {}", self.i)),
        };
        self.depth -= 1;
        result
    }
    fn unquoted(&mut self) -> Result<String, String> {
        let start = self.i;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_whitespace()
                || matches!(byte, b'{' | b'}' | b'[' | b']' | b',' | b':' | b'"')
            {
                break;
            }
            self.i += 1;
        }
        if self.i == start {
            return Err(format!("expected token at byte {}", self.i));
        }
        std::str::from_utf8(&self.b[start..self.i])
            .map(str::to_owned)
            .map_err(|_| "invalid UTF-8 token".into())
    }
    fn unquoted_value(&mut self) -> Result<JsonVal, String> {
        let token = self.unquoted()?;
        Ok(match token.as_str() {
            "null" => JsonVal::Null,
            "true" => JsonVal::Bool(true),
            "false" => JsonVal::Bool(false),
            _ => {
                if let Ok(value) = token.parse::<i64>() {
                    JsonVal::Int(value)
                } else if let Ok(value) = token.parse::<f64>() {
                    if value.is_finite() {
                        JsonVal::Double(value)
                    } else {
                        JsonVal::Str(token)
                    }
                } else {
                    JsonVal::Str(token)
                }
            }
        })
    }

    fn literal(&mut self, lit: &str) -> Result<(), String> {
        if self.b[self.i..].starts_with(lit.as_bytes()) {
            self.i += lit.len();
            Ok(())
        } else {
            Err(format!("expected literal {lit:?} at byte {}", self.i))
        }
    }

    fn object(&mut self) -> Result<JsonVal, String> {
        self.expect(b'{')?;
        let mut out = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(JsonVal::Object(out));
        }
        loop {
            self.skip_ws();
            let k = if self.lenient && self.peek() != Some(b'"') {
                self.unquoted()?
            } else {
                self.string()?
            };
            self.skip_ws();
            self.expect(b':')?;
            let v = self.value()?;
            out.push((k, v));
            self.skip_ws();
            match self.next() {
                Some(b',') => {
                    self.skip_ws();
                    if self.trailing_comma && self.peek() == Some(b'}') {
                        self.i += 1;
                        break;
                    }
                    continue;
                }
                Some(b'}') => break,
                other => return Err(format!("expected , or }} at byte {} got {other:?}", self.i)),
            }
        }
        Ok(JsonVal::Object(out))
    }

    fn array(&mut self) -> Result<JsonVal, String> {
        self.expect(b'[')?;
        let mut out = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(JsonVal::Array(out));
        }
        loop {
            let v = self.value()?;
            out.push(v);
            self.skip_ws();
            match self.next() {
                Some(b',') => {
                    self.skip_ws();
                    if self.trailing_comma && self.peek() == Some(b']') {
                        self.i += 1;
                        break;
                    }
                    continue;
                }
                Some(b']') => break,
                other => return Err(format!("expected , or ] at byte {} got {other:?}", self.i)),
            }
        }
        Ok(JsonVal::Array(out))
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = Vec::new();
        loop {
            let Some(c) = self.next() else {
                return Err("unterminated string".into());
            };
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(e) = self.next() else {
                        return Err("unterminated escape".into());
                    };
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0c),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let hex = self
                                .b
                                .get(self.i..self.i + 4)
                                .ok_or("truncated \\u escape")?;
                            let code = u16::from_str_radix(
                                std::str::from_utf8(hex).map_err(|_| "bad \\u escape")?,
                                16,
                            )
                            .map_err(|_| "bad \\u escape")?;
                            self.i += 4;
                            // encode the code point as UTF-8
                            let c = char::from_u32(u32::from(code)).unwrap_or('\u{fffd}');
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                        }
                        other => return Err(format!("bad escape \\{other:?}")),
                    }
                }
                c if c < 0x20 => return Err(format!("control char in string at byte {}", self.i)),
                _ => out.push(c),
            }
        }
        String::from_utf8(out).map_err(|_| "string is not utf-8".to_string())
    }

    fn number(&mut self) -> Result<JsonVal, String> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.i += 1;
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.i += 1;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            is_float = true;
            self.i += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.i += 1;
            }
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        let text = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "bad number")?;
        if is_float {
            text.parse::<f64>()
                .map(JsonVal::Double)
                .map_err(|_| format!("bad number {text:?}"))
        } else {
            text.parse::<i64>()
                .map(JsonVal::Int)
                .map_err(|_| format!("bad number {text:?}"))
        }
    }
}
