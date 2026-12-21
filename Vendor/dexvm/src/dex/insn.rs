//! DEX instruction decoding.
//!
//! Decodes raw `u16` code units into a pre-decoded `Insn` form: literals are
//! sign/zero extended, register numbers extracted, branch targets and switch
//! payloads resolved to absolute code-unit positions. The interpreter then
//! only has to match on `Insn`, which keeps the hot loop small.
//!
//! Format reference: <https://source.android.com/docs/core/runtime/dalvik-bytecode>
//! Register field sizes: 4-bit A (12x, 11n, 22s, 22b, 22c, 22t, 35c, 10t)
//! vs 8-bit A (11x, 10t?, 21c, 21s, 21h, 21t, 31i, 31c, 31t, 22x, 23x, 32x, 3rc, 51l).

use std::sync::Arc;

use super::read::DexError;

/// Argument registers of an invoke (format 35c: up to 5 packed regs, /range: base).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Args {
    pub count: u8,
    pub regs: [u8; 5],
    pub range: bool,
    pub base: u16,
}

impl Args {
    pub fn reg_at(&self, i: u8) -> u16 {
        if self.range {
            self.base + u16::from(i)
        } else {
            u16::from(self.regs[i as usize])
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvokeKind {
    Virtual,
    Super,
    Direct,
    Static,
    Interface,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrayElem {
    Int,
    Wide,
    Obj,
    Bool,
    Byte,
    Char,
    Short,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    CmplFloat,
    CmpgFloat,
    CmplDouble,
    CmpgDouble,
    CmpLong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IfOp {
    Eq,
    Ne,
    Lt,
    Ge,
    Gt,
    Le,
    Ez,
    Nz,
    Ltz,
    Gez,
    Gtz,
    Lez,
}

// Format 12x. Rust float-to-int casts saturate and yield zero for NaN.
macro_rules! unary_ops {
    ($emit:ident) => {
        $emit! {
            0x7b NegInt Int(x) => Int(x.wrapping_neg());
            0x7c NotInt Int(x) => Int(!x);
            0x7d NegLong Long(x) => Long(x.wrapping_neg());
            0x7e NotLong Long(x) => Long(!x);
            0x7f NegFloat Float(x) => Float(-x);
            0x80 NegDouble Double(x) => Double(-x);
            0x81 IntToLong Int(x) => Long(i64::from(x));
            0x82 IntToFloat Int(x) => Float(x as f32);
            0x83 IntToDouble Int(x) => Double(f64::from(x));
            0x84 LongToInt Long(x) => Int(x as i32);
            0x85 LongToFloat Long(x) => Float(x as f32);
            0x86 LongToDouble Long(x) => Double(x as f64);
            0x87 FloatToInt Float(x) => Int(x as i32);
            0x88 FloatToLong Float(x) => Long(x as i64);
            0x89 FloatToDouble Float(x) => Double(f64::from(x));
            0x8a DoubleToInt Double(x) => Int(x as i32);
            0x8b DoubleToLong Double(x) => Long(x as i64);
            0x8c DoubleToFloat Double(x) => Float(x as f32);
            0x8d IntToByte Int(x) => Int(x as i8 as i32);
            0x8e IntToChar Int(x) => Int(x as u16 as i32);
            0x8f IntToShort Int(x) => Int(x as i16 as i32);
        }
    };
}
pub(crate) use unary_ops;

macro_rules! unary_decoder {
    ($($code:literal $op:ident $from:ident($x:ident) => $to:ident($value:expr);)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Unop { $($op,)+ }
        fn unary_opcode(op: u8) -> Unop {
            match op { $($code => Unop::$op,)+ _ => unreachable!("not a 12x unary opcode") }
        }
    };
}
unary_ops!(unary_decoder);

/// Register interpretation specified by an arithmetic opcode. Constants and
/// moves carry untyped bits, so the value variant cannot determine this type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumericType {
    Int,
    Long,
    Float,
    Double,
}

/// Binary operation; operand interpretation is retained separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binop {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Ushr,
}

/// `rsub-int`: computed as `lit - src` rather than `src op lit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LitOp {
    Bin(Binop),
    Rsub,
}

impl LitOp {
    /// The underlying binary operation (rsub maps to Sub with operands
    /// swapped, which the interpreter handles).
    pub fn to_binop(self) -> Binop {
        match self {
            LitOp::Bin(b) => b,
            LitOp::Rsub => Binop::Sub,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FillArray {
    Byte(Vec<u8>),
    Short(Vec<u16>),
    Char(Vec<u16>),
    Int(Vec<u32>),
    Wide(Vec<u64>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SparseSwitchTable {
    pub keys: Box<[i32]>,
    pub targets: Box<[i32]>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Insn {
    Nop,
    Move(u16, u16),
    MoveWide(u16, u16),
    MoveResult(u8),
    MoveResultWide(u8),
    MoveException(u8),
    ReturnVoid,
    Return(u8),
    ReturnWide(u8),
    Const4(u8, i8),
    Const16(u8, i16),
    Const(u8, i32),
    ConstHigh16(u8, i32),
    ConstWide16(u8, i64),
    ConstWide32(u8, i64),
    ConstWide(u8, i64),
    ConstWideHigh16(u8, i64),
    ConstString(u8, u32),
    ConstStringJumbo(u8, u32),
    ConstClass(u8, u32),
    ConstMethodHandle(u8, u32),
    ConstMethodType(u8, u32),
    MonitorEnter(u8),
    MonitorExit(u8),
    CheckCast(u8, u32),
    InstanceOf(u8, u8, u32),
    ArrayLength(u8, u8),
    NewInstance(u8, u32),
    NewArray(u8, u8, u32),
    FilledNewArray(Args, u32),
    FillArrayData(u8, u32, Box<FillArray>),
    Throw(u8),
    Goto(u32),
    PackedSwitch(u8, u32, i32, Box<[i32]>),
    SparseSwitch(u8, u32, Box<SparseSwitchTable>),
    Cmp(CmpOp, u8, u8, u8),
    If(IfOp, u8, u8, u32),
    IfZ(IfOp, u8, u32),
    AGet(ArrayElem, u8, u8, u8),
    APut(ArrayElem, u8, u8, u8),
    IGet(u8, u8, u32),
    IGetWide(u8, u8, u32),
    IGetObj(u8, u8, u32),
    IPut(u8, u8, u32),
    IPutWide(u8, u8, u32),
    IPutObj(u8, u8, u32),
    SGet(u8, u32),
    SGetWide(u8, u32),
    SGetObj(u8, u32),
    SPut(u8, u32),
    SPutWide(u8, u32),
    SPutObj(u8, u32),
    Invoke(InvokeKind, u32, Args),
    Unop(Unop, u8, u8),
    Binop(Binop, NumericType, u8, u8, u8),
    BinopLit(LitOp, u8, u8, i32),
}

/// Decode one instruction at `pc` (code-unit index) in `insns`.
/// Returns `(Insn, next_pc)`.
mod decode;
mod stream;
pub use decode::decode;
pub use stream::{decode_all, decode_for_audit, Decoded};

#[cfg(test)]
mod tests;
