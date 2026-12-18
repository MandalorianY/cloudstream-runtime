use super::*;

pub(crate) trait ArrayElement: Copy {
    fn slice(array: &ArrayData) -> Option<&[Self]>;
}

// Keep allocation, accounting and register conversions in lockstep. Object
// arrays use the actual component class on the guest object, not this tag.
macro_rules! array_storage {
    ($($kind:ident($ty:ty), $desc:literal, $reg:ident, $decode:expr;)+) => {
        #[derive(Debug, Clone)]
        pub enum ArrayData {
            $($kind(Vec<$ty>),)+
            Obj(Vec<JValue>),
        }

        $(impl ArrayElement for $ty {
            fn slice(array: &ArrayData) -> Option<&[Self]> {
                match array { ArrayData::$kind(v) => Some(v), _ => None }
            }
        })+

        impl ArrayData {
            pub fn new(elem_desc: &str, len: usize) -> Self {
                match elem_desc {
                    $($desc => Self::$kind(vec![<$ty>::default(); len]),)+
                    _ => Self::Obj(vec![JValue::Null; len]),
                }
            }

            pub fn elem_desc(&self) -> &'static str {
                match self { $(Self::$kind(_) => $desc,)+ Self::Obj(_) => "Ljava/lang/Object;" }
            }

            pub fn len(&self) -> usize {
                match self { $(Self::$kind(v) => v.len(),)+ Self::Obj(v) => v.len() }
            }

            pub(super) fn storage_bytes(&self) -> usize {
                self.len().saturating_mul(match self {
                    $(Self::$kind(_) => std::mem::size_of::<$ty>(),)+
                    Self::Obj(_) => std::mem::size_of::<JValue>(),
                })
            }

            pub fn get(&self, i: usize) -> JValue {
                match self {
                    $(Self::$kind(v) => JValue::$reg(v[i].into()),)+
                    Self::Obj(v) => v[i],
                }
            }

            pub fn set(&mut self, i: usize, value: JValue) {
                match self {
                    $(Self::$kind(v) => v[i] = ($decode)(value),)+
                    Self::Obj(v) => v[i] = value,
                }
            }

            pub(crate) fn fill(&mut self, range: std::ops::Range<usize>, value: JValue) {
                if range.is_empty() { return; }
                match self {
                    $(Self::$kind(v) => v[range].fill(($decode)(value)),)+
                    Self::Obj(v) => v[range].fill(value),
                }
            }
        }
    };
}

array_storage! {
    Byte(i8), "B", Int, |v: JValue| v.as_int() as i8;
    Char(u16), "C", Int, |v: JValue| v.as_int() as u16;
    Short(i16), "S", Int, |v: JValue| v.as_int() as i16;
    Int(i32), "I", Int, |v: JValue| v.as_int();
    Long(i64), "J", Long, |v: JValue| v.as_long();
    Bool(bool), "Z", Int, |v: JValue| v.truthy();
    Float(f32), "F", Float, |v| match v {
        JValue::Float(f) => f,
        JValue::Int(i) => i as f32,
        _ => panic!("float array store of {v:?}"),
    };
    Double(f64), "D", Double, |v| match v {
        JValue::Double(f) => f,
        JValue::Float(f) => f64::from(f),
        JValue::Long(l) => l as f64,
        JValue::Int(i) => f64::from(i),
        _ => panic!("double array store of {v:?}"),
    };
}

impl ArrayData {
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn snapshot(&self) -> Vec<JValue> {
        (0..self.len()).map(|i| self.get(i)).collect()
    }
}
