//! Pull one token at a time through the guest Reader. No conversion to a map:
//! object order, duplicate names and the spelling of numbers are observable.
use super::*;

const TOKEN: &str = "Landroid/util/JsonToken;";
const NAMES: [&str; 10] = [
    "BEGIN_ARRAY",
    "END_ARRAY",
    "BEGIN_OBJECT",
    "END_OBJECT",
    "NAME",
    "STRING",
    "NUMBER",
    "BOOLEAN",
    "NULL",
    "END_DOCUMENT",
];
const CHUNK: usize = 1024;
const MAX_TOKEN: usize = 256 * 1024;
const MAX_DEPTH: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    BeginArray,
    EndArray,
    BeginObject,
    EndObject,
    Name,
    String,
    Number,
    Boolean,
    Null,
    End,
}
use Kind::{BeginArray, BeginObject, Boolean, End, EndArray, EndObject, Name, Null, Number};

#[derive(Clone, Copy)]
enum Scope {
    Root,
    Array(bool),
    Object(bool),
    Value,
    Done,
}

#[derive(Clone)]
pub struct Cursor {
    scopes: Vec<Scope>,
    pending: Option<(Kind, String)>,
    index: usize,
    end: usize,
    eof: bool,
    closed: bool,
}

struct Input<'a> {
    vm: &'a mut Vm,
    source: JValue,
    buffer: JValue,
    cursor: &'a mut Cursor,
}

fn wrong(vm: &mut Vm, reason: &str) -> NatErr {
    guest_exception(vm, "Ljava/lang/IllegalStateException;", reason)
}

impl Input<'_> {
    fn look(&mut self) -> Result<Option<u16>, NatErr> {
        let c = &mut self.cursor;
        if c.eof {
            return Ok(None);
        }
        if c.index == c.end {
            self.vm.execution.check().map_err(nat_fatal)?;
            let n = inv_virt(
                self.vm,
                self.source,
                "read",
                "([CII)I",
                &[self.buffer, JValue::Int(0), JValue::Int(CHUNK as i32)],
            )?
            .as_int();
            if n == -1 {
                c.eof = true;
                return Ok(None);
            }
            if !(1..=CHUNK as i32).contains(&n) {
                return Err(ioe(self.vm, "invalid reader count"));
            }
            c.index = 0;
            c.end = n as usize;
        }
        let Some(Native::Array(ArrayData::Char(buf))) = payload(self.vm, self.buffer) else {
            return Err(ioe(self.vm, "invalid reader buffer"));
        };
        Ok(Some(buf[c.index]))
    }

    fn nonspace(&mut self) -> Result<Option<u16>, NatErr> {
        loop {
            let unit = self.look()?;
            if !matches!(unit, Some(9 | 10 | 13 | 32)) {
                return Ok(unit);
            }
            self.cursor.index += 1;
        }
    }

    fn quoted(&mut self) -> Result<String, NatErr> {
        self.cursor.index += 1;
        let mut units = vec![34];
        let mut escaped = false;
        loop {
            if units.len() >= MAX_TOKEN {
                return Err(ioe(self.vm, "JSON string limit"));
            }
            let Some(ch) = self.look()? else {
                return Err(ioe(self.vm, "unterminated JSON string"));
            };
            self.cursor.index += 1;
            units.push(ch);
            if ch == 34 && !escaped {
                break;
            }
            escaped = ch == 92 && !escaped;
        }
        let text = String::from_utf16(&units).map_err(|_| ioe(self.vm, "invalid JSON UTF-16"))?;
        serde_json::from_str(&text).map_err(|_| ioe(self.vm, "invalid JSON string"))
    }

    fn scalar(&mut self) -> Result<(Kind, String), NatErr> {
        let mut s = String::new();
        while let Some(ch) = self.look()? {
            if matches!(ch, 9 | 10 | 13 | 32 | 44 | 93 | 125) {
                break;
            }
            if ch > 127 || s.len() >= MAX_TOKEN {
                return Err(ioe(self.vm, "invalid JSON literal"));
            }
            s.push(ch as u8 as char);
            self.cursor.index += 1;
        }
        let kind = match s.as_str() {
            "true" | "false" => Boolean,
            "null" => Null,
            _ if valid_number(&s) => Number,
            _ => return Err(ioe(self.vm, "invalid JSON literal")),
        };
        Ok((kind, s))
    }

    fn scan(&mut self) -> Result<(Kind, String), NatErr> {
        let scope = *self.cursor.scopes.last().expect("root scope");
        let mut ch = self.nonspace()?;
        match scope {
            Scope::Done if ch.is_none() => return Ok((End, String::new())),
            Scope::Done => return Err(ioe(self.vm, "trailing JSON data")),
            Scope::Root if ch == Some(0xfeff) => {
                self.cursor.index += 1;
                ch = self.nonspace()?;
            }
            Scope::Array(first) | Scope::Object(first) => {
                let object = matches!(scope, Scope::Object(_));
                if ch == Some(if object { 125 } else { 93 }) {
                    self.cursor.index += 1;
                    return Ok((if object { EndObject } else { EndArray }, String::new()));
                }
                if !first {
                    if ch != Some(44) {
                        return Err(ioe(self.vm, "expected comma"));
                    }
                    self.cursor.index += 1;
                    ch = self.nonspace()?;
                }
                if object {
                    if ch != Some(34) {
                        return Err(ioe(self.vm, "expected JSON name"));
                    }
                    return Ok((Name, self.quoted()?));
                }
            }
            Scope::Value => {
                if ch != Some(58) {
                    return Err(ioe(self.vm, "expected colon"));
                }
                self.cursor.index += 1;
                ch = self.nonspace()?;
            }
            _ => {}
        }
        match ch {
            Some(91 | 123) => {
                if self.cursor.scopes.len() > MAX_DEPTH {
                    return Err(ioe(self.vm, "JSON nesting limit"));
                }
                self.cursor.index += 1;
                Ok((
                    if ch == Some(91) {
                        BeginArray
                    } else {
                        BeginObject
                    },
                    String::new(),
                ))
            }
            Some(34) => Ok((Kind::String, self.quoted()?)),
            None => Err(ioe(self.vm, "unexpected end of JSON")),
            _ => self.scalar(),
        }
    }

    fn kind(&mut self) -> Result<Kind, NatErr> {
        if let Some((kind, _)) = &self.cursor.pending {
            return Ok(*kind);
        }
        let token = self.scan()?;
        let kind = token.0;
        self.cursor.pending = Some(token);
        Ok(kind)
    }

    fn consume(&mut self, allowed: &[Kind]) -> Result<String, NatErr> {
        let kind = self.kind()?;
        if !allowed.contains(&kind) {
            return Err(wrong(self.vm, "unexpected JSON token"));
        }
        let scopes = &mut self.cursor.scopes;
        match kind {
            EndObject | EndArray => {
                scopes.pop();
            }
            Name => *scopes.last_mut().unwrap() = Scope::Value,
            End => return Err(wrong(self.vm, "end of JSON document")),
            _ => {
                let parent = scopes.last_mut().unwrap();
                *parent = match *parent {
                    Scope::Root => Scope::Done,
                    Scope::Array(_) => Scope::Array(false),
                    _ => Scope::Object(false),
                };
                match kind {
                    BeginArray => scopes.push(Scope::Array(true)),
                    BeginObject => scopes.push(Scope::Object(true)),
                    _ => {}
                }
            }
        }
        Ok(self.cursor.pending.take().unwrap().1)
    }
}

// Validate syntax without converting through a floating-point representation.
fn valid_number(text: &str) -> bool {
    let mut bytes = text.bytes().peekable();
    bytes.next_if_eq(&b'-');
    if bytes.next_if_eq(&b'0').is_none() {
        if bytes.next_if(u8::is_ascii_digit).is_none() {
            return false;
        }
        while bytes.next_if(u8::is_ascii_digit).is_some() {}
    }
    if bytes.next_if_eq(&b'.').is_some() {
        if bytes.next_if(u8::is_ascii_digit).is_none() {
            return false;
        }
        while bytes.next_if(u8::is_ascii_digit).is_some() {}
    }
    if bytes.next_if(|x| matches!(x, b'e' | b'E')).is_some() {
        bytes.next_if(|x| matches!(x, b'-' | b'+'));
        if bytes.next_if(u8::is_ascii_digit).is_none() {
            return false;
        }
        while bytes.next_if(u8::is_ascii_digit).is_some() {}
    }
    bytes.next().is_none()
}

pub(super) fn init(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    let buffer = alloc_arr(vm, "C", CHUNK, || ArrayData::Char(vec![0; CHUNK]))?;
    vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::JsonReader {
        reader: a[1],
        buffer,
        cursor: Some(Box::new(Cursor {
            scopes: vec![Scope::Root],
            pending: None,
            index: 0,
            end: 0,
            eof: false,
            closed: false,
        })),
    });
    Ok(JValue::Null)
}

fn with_input(vm: &mut Vm, a: &[JValue], op: impl FnOnce(&mut Input<'_>) -> R) -> R {
    // Keep source and char[] traced while a guest read can re-enter the VM.
    require_payload!(mut vm, a[0] => Native::JsonReader { reader, buffer, cursor });
    let (source, buffer) = (*reader, *buffer);
    let Some(mut state) = cursor.take() else {
        return Err(wrong(vm, "recursive JSON read"));
    };
    let result = if state.closed {
        Err(wrong(vm, "JsonReader closed"))
    } else {
        op(&mut Input {
            vm,
            source,
            buffer,
            cursor: &mut state,
        })
    };
    if let Some(Native::JsonReader { cursor, .. }) = payload_mut(vm, a[0]) {
        *cursor = Some(state);
    }
    result
}

fn token(vm: &mut Vm, index: usize) -> R {
    let class_desc = vm.intern(TOKEN);
    let name = vm.intern(NAMES[index]);
    vm.static_field_get(crate::vm::FieldRef {
        class_desc,
        name,
        ty: class_desc,
    })
    .map_err(nat_fatal)
}

pub(super) fn values(vm: &mut Vm, _: &[JValue]) -> R {
    let items = (0..NAMES.len())
        .map(|i| token(vm, i))
        .collect::<Result<Vec<_>, _>>()?;
    object_array(vm, TOKEN, items)
}

pub(super) fn peek(vm: &mut Vm, a: &[JValue]) -> R {
    with_input(vm, a, |i| {
        let kind = i.kind()?;
        token(i.vm, kind as usize)
    })
}

pub(super) fn has_next(vm: &mut Vm, a: &[JValue]) -> R {
    with_input(vm, a, |i| {
        Ok(JValue::Int(
            (!matches!(i.kind()?, EndArray | EndObject | End)).into(),
        ))
    })
}

macro_rules! structural {
    ($name:ident,$kind:ident) => {
        pub(super) fn $name(vm: &mut Vm, a: &[JValue]) -> R {
            with_input(vm, a, |i| {
                i.consume(&[$kind])?;
                Ok(JValue::Null)
            })
        }
    };
}
structural!(begin_array, BeginArray);
structural!(end_array, EndArray);
structural!(begin_object, BeginObject);
structural!(end_object, EndObject);
structural!(null, Null);

pub(super) fn string(vm: &mut Vm, a: &[JValue]) -> R {
    with_input(vm, a, |i| {
        let s = i.consume(&[Kind::String, Number])?;
        Ok(new_str(i.vm, &s))
    })
}
pub(super) fn name(vm: &mut Vm, a: &[JValue]) -> R {
    with_input(vm, a, |i| {
        let s = i.consume(&[Name])?;
        Ok(new_str(i.vm, &s))
    })
}
pub(super) fn boolean(vm: &mut Vm, a: &[JValue]) -> R {
    with_input(vm, a, |i| {
        Ok(JValue::Int((i.consume(&[Boolean])? == "true").into()))
    })
}
fn numeric(vm: &mut Vm, a: &[JValue], convert: impl FnOnce(&str) -> Option<JValue>) -> R {
    with_input(vm, a, |i| {
        if !matches!(i.kind()?, Number | Kind::String) {
            return Err(wrong(i.vm, "expected number"));
        }
        let value = convert(&i.cursor.pending.as_ref().unwrap().1).ok_or_else(|| {
            NatErr::Throw(i.vm.throwable_of("Ljava/lang/NumberFormatException;", "invalid number"))
        })?;
        i.consume(&[Number, Kind::String])?;
        Ok(value)
    })
}
pub(super) fn double(vm: &mut Vm, a: &[JValue]) -> R {
    numeric(vm, a, |s| {
        s.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(JValue::Double)
    })
}
pub(super) fn long(vm: &mut Vm, a: &[JValue]) -> R {
    numeric(vm, a, |s| s.parse().ok().map(JValue::Long))
}
pub(super) fn int(vm: &mut Vm, a: &[JValue]) -> R {
    numeric(vm, a, |s| s.parse().ok().map(JValue::Int))
}
pub(super) fn skip(vm: &mut Vm, a: &[JValue]) -> R {
    with_input(vm, a, |i| {
        let depth = i.cursor.scopes.len();
        if matches!(i.kind()?, End | EndArray | EndObject) {
            return Err(wrong(i.vm, "no value to skip"));
        }
        loop {
            let kind = i.kind()?;
            i.consume(&[kind])?;
            if i.cursor.scopes.len() <= depth {
                return Ok(JValue::Null);
            }
        }
    })
}
pub(super) fn close(vm: &mut Vm, a: &[JValue]) -> R {
    let Some(Native::JsonReader {
        reader,
        cursor: Some(c),
        ..
    }) = payload_mut(vm, a[0])
    else {
        return Err(wrong(vm, "invalid JSON reader"));
    };
    if c.closed {
        return Ok(JValue::Null);
    }
    c.closed = true;
    c.pending = None;
    let source = *reader;
    inv_virt(vm, source, "close", "()V", &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn make(vm: &mut Vm, text: &str) -> JValue {
        let s = vm.alloc_string(text);
        let class = vm.ensure_class_by_desc("Ljava/io/StringReader;").unwrap();
        let source = JValue::Obj(vm.alloc_instance(class).unwrap());
        vm.invoke_virtual_args(source, "<init>", "(Ljava/lang/String;)V", vec![s])
            .unwrap();
        let class = vm.ensure_class_by_desc("Ljava/io/BufferedReader;").unwrap();
        let buffer = JValue::Obj(vm.alloc_instance(class).unwrap());
        vm.invoke_virtual_args(
            buffer,
            "<init>",
            "(Ljava/io/Reader;I)V",
            vec![source, JValue::Int(7)],
        )
        .unwrap();
        let class = vm
            .ensure_class_by_desc("Landroid/util/JsonReader;")
            .unwrap();
        let json = JValue::Obj(vm.alloc_instance(class).unwrap());
        vm.invoke_virtual_args(json, "<init>", "(Ljava/io/Reader;)V", vec![buffer])
            .unwrap();
        json
    }
    #[test]
    fn guest_preserves_tokens_and_names_across_reads_and_gc() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let prefix = " ".repeat(1016);
        let input = prefix + r#"{"x":"😀\n","x":[true,null,{"nested":[1,2]},9007199254740993]}"#;
        let r = make(&mut vm, &input);
        let all = vm
            .invoke_static(TOKEN, "values", "()[Landroid/util/JsonToken;", vec![])
            .unwrap();
        let Some(Native::Array(ArrayData::Obj(tokens))) = payload(&vm, all) else {
            panic!()
        };
        let tokens = tokens.clone();
        let call = |vm: &mut Vm, n: &str, s: &str| vm.invoke_virtual_args(r, n, s, vec![]).unwrap();
        for _ in 0..2 {
            assert_eq!(
                call(&mut vm, "peek", "()Landroid/util/JsonToken;"),
                tokens[2]
            );
        }
        call(&mut vm, "beginObject", "()V");
        vm.gc(&[r.as_obj()]);
        let first = call(&mut vm, "nextName", "()Ljava/lang/String;");
        assert_eq!(jstr(&mut vm, first).unwrap(), "x");
        let s = call(&mut vm, "nextString", "()Ljava/lang/String;");
        assert_eq!(jstr(&mut vm, s).unwrap(), "😀\n");
        let second = call(&mut vm, "nextName", "()Ljava/lang/String;");
        assert_eq!(jstr(&mut vm, second).unwrap(), "x");
        call(&mut vm, "beginArray", "()V");
        let t = call(&mut vm, "peek", "()Landroid/util/JsonToken;");
        assert_eq!(
            vm.invoke_virtual_args(t, "ordinal", "()I", vec![]).unwrap(),
            JValue::Int(7)
        );
        assert_eq!(call(&mut vm, "nextBoolean", "()Z"), JValue::Int(1));
        call(&mut vm, "nextNull", "()V");
        call(&mut vm, "skipValue", "()V");
        assert_eq!(
            call(&mut vm, "nextLong", "()J"),
            JValue::Long(9007199254740993)
        );
        assert_eq!(call(&mut vm, "hasNext", "()Z"), JValue::Int(0));
        call(&mut vm, "endArray", "()V");
        call(&mut vm, "endObject", "()V");
        assert_eq!(
            call(&mut vm, "peek", "()Landroid/util/JsonToken;"),
            tokens[9]
        );
        call(&mut vm, "close", "()V");
        assert!(peek(&mut vm, &[r]).is_err());
    }
    #[test]
    fn malformed_and_overdeep_values_do_not_look_like_empty_documents() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        for bad in [
            "[1,]",
            "[01]",
            "[1e]",
            "{\"x\" true}",
            "[null",
            r#"["\z"]"#,
            &"[".repeat(130),
        ] {
            let r = make(&mut vm, bad);
            assert!(skip(&mut vm, &[r]).is_err(), "{bad}");
        }
        let r = make(&mut vm, "[false,1.20e-3]");
        begin_array(&mut vm, &[r]).unwrap();
        assert!(string(&mut vm, &[r]).is_err());
        assert_eq!(boolean(&mut vm, &[r]).unwrap(), JValue::Int(0));
        let n = string(&mut vm, &[r]).unwrap();
        assert_eq!(jstr(&mut vm, n).unwrap(), "1.20e-3");
    }
}
