use super::*;
mod arithmetic;
mod operands;
use arithmetic::*;

impl Vm {
    pub(super) fn step(&mut self, f: &mut Frame) -> Result<StepOutcome, JvmError> {
        let decoded = &f.decoded;
        let insns = &decoded.insns;
        let pc = f.pc;
        if pc >= decoded.words as usize {
            return Err(JvmError::Fatal(format!(
                "pc {pc} past end of method {}/{}",
                self.str_of(self.classes[f.class as usize].descriptor),
                self.str_of(self.classes[f.class as usize].methods[f.slot as usize].name)
            )));
        }
        f.err_pc = pc;
        let idx = if decoded.units.get(f.next_index) == Some(&(pc as u32)) {
            f.next_index
        } else {
            decoded
                .units
                .binary_search(&(pc as u32))
                .unwrap_or_else(|i| i.saturating_sub(1))
        };
        f.next_index = idx + 1;
        let next_pc = pc + decoded.sizes[idx] as usize;
        let insn = &insns[idx];
        let out = match insn {
            Insn::Nop => Flow::Next(0),
            Insn::Move(d, s) => {
                f.regs[*d as usize] = f.regs[*s as usize];
                Flow::Next(0)
            }
            Insn::MoveWide(d, s) => {
                let src = usize::from(*s);
                f.regs.copy_within(src..src + 2, usize::from(*d));
                Flow::Next(0)
            }
            Insn::Const4(d, lit) => {
                f.regs[*d as usize] = JValue::Int(i32::from(*lit));
                Flow::Next(0)
            }
            Insn::Const16(d, lit) => {
                f.regs[*d as usize] = JValue::Int(i32::from(*lit));
                Flow::Next(0)
            }
            Insn::Const(d, lit) => {
                f.regs[*d as usize] = JValue::Int(*lit);
                Flow::Next(0)
            }
            Insn::ConstHigh16(d, lit) => {
                f.regs[*d as usize] = JValue::Int(*lit);
                Flow::Next(0)
            }
            Insn::ConstWide16(d, lit) | Insn::ConstWide32(d, lit) => {
                f.regs[*d as usize] = JValue::Long(*lit);
                Flow::Next(0)
            }
            Insn::ConstWide(d, lit) => {
                f.regs[*d as usize] = JValue::Long(*lit);
                Flow::Next(0)
            }
            Insn::ConstWideHigh16(d, lit) => {
                f.regs[*d as usize] = JValue::Long(*lit);
                Flow::Next(0)
            }
            Insn::ConstString(d, str_idx) | Insn::ConstStringJumbo(d, str_idx) => {
                let s = self.dex_at(f.dex).strings[*str_idx as usize].to_owned();
                f.regs[*d as usize] = self.alloc_string(&s);
                Flow::Next(0)
            }
            Insn::ConstClass(d, type_idx) => {
                let c = self.ensure_class_by_type(f.dex, *type_idx)?;
                f.regs[*d as usize] = self.class_obj(c)?;
                Flow::Next(0)
            }
            Insn::MoveResult(d) | Insn::MoveResultWide(d) => {
                f.regs[*d as usize] = f.result;
                Flow::Next(0)
            }
            Insn::MoveException(d) => {
                f.regs[*d as usize] = f.pending_exc.take().unwrap_or(JValue::Null);
                Flow::Next(0)
            }
            Insn::ConstMethodHandle(..) | Insn::ConstMethodType(..) => {
                return Err(JvmError::Fatal(
                    "const-method-handle/type unsupported".into(),
                ));
            }
            Insn::MonitorEnter(d) | Insn::MonitorExit(d) => {
                let o = match f.regs[*d as usize] {
                    JValue::Obj(o) => o,
                    _ => return Ok(StepOutcome::Throw(JValue::Obj(self.err_npe()))),
                };
                let is_enter = matches!(insn, Insn::MonitorEnter(_));
                if is_enter {
                    *self.monitors.entry(o).or_insert(0) += 1;
                } else {
                    let n = self.monitors.entry(o).or_insert(0);
                    *n = n.saturating_sub(1);
                    let done = *n == 0;
                    if done {
                        self.monitors.remove(&o);
                    }
                }
                Flow::Next(0)
            }
            Insn::CheckCast(d, type_idx) => {
                let target = self.ensure_class_by_type(f.dex, *type_idx)?;
                if let JValue::Obj(o) = f.regs[*d as usize] {
                    let oc = self.arena.objects[o as usize].class;
                    if !self.is_assignable(oc, target)? {
                        return Ok(StepOutcome::Throw(JValue::Obj(self.err_cce(format!(
                            "{} cannot be cast to {}",
                            self.class_desc_str(oc),
                            self.dex_at(f.dex).type_descriptor(*type_idx)
                        )))));
                    }
                }
                Flow::Next(0)
            }
            Insn::InstanceOf(d, src, type_idx) => {
                let target = self.ensure_class_by_type(f.dex, *type_idx)?;
                let r = match f.regs[*src as usize] {
                    JValue::Obj(o) => {
                        self.is_assignable(self.arena.objects[o as usize].class, target)?
                    }
                    // untyped register zero in a reference slot behaves as null
                    _ => false,
                };
                f.regs[*d as usize] = JValue::Int(i32::from(r));
                Flow::Next(0)
            }
            Insn::ArrayLength(d, src) => {
                let o = match f.regs[*src as usize] {
                    JValue::Obj(o) => o,
                    _ => return Ok(StepOutcome::Throw(JValue::Obj(self.err_npe()))),
                };
                let len = match &self.arena.objects[o as usize].native {
                    Some(Native::Array(a)) => a.len(),
                    _ => return Err(JvmError::Fatal("array-length on non-array".into())),
                };
                f.regs[*d as usize] = JValue::Int(len as i32);
                Flow::Next(0)
            }
            Insn::NewInstance(d, type_idx) => {
                let class_id = self.ensure_class_by_type(f.dex, *type_idx)?;
                self.ensure_class_initialized(class_id)?;
                f.regs[*d as usize] = JValue::Obj(self.alloc_instance(class_id)?);
                Flow::Next(0)
            }
            Insn::NewArray(d, size_reg, type_idx) => {
                let n = f.regs[*size_reg as usize].as_int();
                if n < 0 {
                    return Ok(StepOutcome::Throw(JValue::Obj(self.err_neg_arr_size())));
                }
                let arr_class = self.ensure_class_by_type(f.dex, *type_idx)?;
                let elem_desc = self
                    .dex_at(f.dex)
                    .type_descriptor(*type_idx)
                    .strip_prefix('[')
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| self.dex_at(f.dex).type_descriptor(*type_idx).to_string());
                self.check_array_allocation(&elem_desc, n as usize)?;
                let data = ArrayData::new(&elem_desc, n as usize);
                f.regs[*d as usize] = JValue::Obj(self.arena.alloc(
                    arr_class,
                    Vec::new(),
                    Some(Native::Array(data)),
                ));
                Flow::Next(0)
            }
            Insn::FilledNewArray(args, type_idx) => {
                let desc = self.dex_at(f.dex).type_descriptor(*type_idx).to_string();
                let elem_desc = desc
                    .strip_prefix('[')
                    .map(|s| s.to_string())
                    .unwrap_or(desc);
                let count = args.count as usize;
                let mut data = ArrayData::new(&elem_desc, count);
                let mut ri = 0u8;

                for i in 0..count {
                    data.set(i, f.regs[args.reg_at(ri) as usize]);
                    ri += 1;
                    if is_wide_desc(&elem_desc) {
                        ri += 1;
                    }
                }
                let arr_class = self.ensure_class_by_type(f.dex, *type_idx)?;
                let o = self
                    .arena
                    .alloc(arr_class, Vec::new(), Some(Native::Array(data)));
                f.result = JValue::Obj(o);
                Flow::Next(0)
            }
            Insn::FillArrayData(d, _, data) => {
                let o = match f.regs[*d as usize] {
                    JValue::Obj(o) => o,
                    _ => return Ok(StepOutcome::Throw(JValue::Obj(self.err_npe()))),
                };
                self.fill_array(o, data)?;
                Flow::Next(0)
            }
            Insn::Throw(d) => {
                let v = f.regs[*d as usize];
                if v.is_null_ref() {
                    return Ok(StepOutcome::Throw(JValue::Obj(self.err_npe())));
                }
                return Ok(StepOutcome::Throw(v));
            }
            Insn::Goto(t) => Flow::Jump(*t as usize),
            Insn::PackedSwitch(d, _, first, targets) => {
                let v = f.regs[*d as usize].as_int();
                let idx = v.wrapping_sub(*first);
                if idx >= 0 && (idx as usize) < targets.len() {
                    Flow::Jump(targets[idx as usize] as usize)
                } else {
                    Flow::Next(0)
                }
            }
            Insn::SparseSwitch(d, _, table) => {
                let v = f.regs[*d as usize].as_int();
                match table.keys.binary_search(&v) {
                    Ok(i) => Flow::Jump(table.targets[i] as usize),
                    Err(_) => Flow::Next(0),
                }
            }
            Insn::Cmp(kind, d, a, b) => {
                let (va, vb) = (f.regs[*a as usize], f.regs[*b as usize]);
                // DEX constants are untyped register bits. The comparison opcode
                // determines whether those bits mean float, double, or long.
                let c = match *kind {
                    CmpOp::CmpLong => va.as_long().cmp(&vb.as_long()) as i32,
                    CmpOp::CmpgFloat | CmpOp::CmplFloat => {
                        let float = |value| match value {
                            JValue::Float(value) => Ok(value),
                            JValue::Int(bits) => Ok(f32::from_bits(bits as u32)),
                            _ => Err(JvmError::Fatal("invalid float comparison operands".into())),
                        };
                        fcmp(float(va)?, float(vb)?, *kind == CmpOp::CmpgFloat)
                    }
                    CmpOp::CmpgDouble | CmpOp::CmplDouble => {
                        let double = |value| match value {
                            JValue::Double(value) => Ok(value),
                            JValue::Long(bits) => Ok(f64::from_bits(bits as u64)),
                            _ => Err(JvmError::Fatal("invalid double comparison operands".into())),
                        };
                        fcmp(double(va)?, double(vb)?, *kind == CmpOp::CmpgDouble)
                    }
                };
                f.regs[*d as usize] = JValue::Int(c);
                Flow::Next(0)
            }
            Insn::If(op, a, b, t) => {
                let (va, vb) = (f.regs[*a as usize], f.regs[*b as usize]);
                let cond = match *op {
                    IfOp::Eq => jval_eq(&va, &vb),
                    IfOp::Ne => !jval_eq(&va, &vb),
                    IfOp::Lt | IfOp::Ge | IfOp::Gt | IfOp::Le => match (va, vb) {
                        (JValue::Int(x), JValue::Int(y)) => ordered_branch(*op, x, y),
                        (JValue::Float(x), JValue::Float(y)) => ordered_branch(*op, x, y),
                        (JValue::Double(x), JValue::Double(y)) => ordered_branch(*op, x, y),
                        _ => false,
                    },
                    _ => false,
                };
                if cond {
                    Flow::Jump(*t as usize)
                } else {
                    Flow::Next(0)
                }
            }
            Insn::IfZ(op, a, t) => {
                let va = f.regs[*a as usize];
                let cond = match *op {
                    IfOp::Ez => va.is_zero(),
                    IfOp::Nz => !va.is_zero(),
                    IfOp::Ltz | IfOp::Gez | IfOp::Gtz | IfOp::Lez => match va {
                        JValue::Int(x) => ordered_branch(*op, x, 0),
                        JValue::Float(x) => ordered_branch(*op, x, 0.0),
                        JValue::Double(x) => ordered_branch(*op, x, 0.0),
                        _ => false,
                    },
                    _ => false,
                };
                if cond {
                    Flow::Jump(*t as usize)
                } else {
                    Flow::Next(0)
                }
            }
            Insn::AGet(_, d, arr, idx) => match self.array_get(f, *arr, *idx) {
                Ok(v) => {
                    f.regs[*d as usize] = v;
                    Flow::Next(0)
                }
                Err(ex) => return Ok(StepOutcome::Throw(ex)),
            },
            Insn::APut(_, src, arr, idx) => match self.array_put(f, *src, *arr, *idx) {
                Ok(()) => Flow::Next(0),
                Err(ex) => return Ok(StepOutcome::Throw(ex)),
            },
            Insn::SGet(d, field_idx)
            | Insn::SGetWide(d, field_idx)
            | Insn::SGetObj(d, field_idx) => {
                let fr = self.field_ref(f.dex, *field_idx)?;
                f.regs[*d as usize] = self.static_field_get(fr)?;
                Flow::Next(0)
            }
            Insn::SPut(src, field_idx)
            | Insn::SPutWide(src, field_idx)
            | Insn::SPutObj(src, field_idx) => {
                let fr = self.field_ref(f.dex, *field_idx)?;
                let v = f.regs[*src as usize];
                match self.static_field_put(fr, v) {
                    Ok(()) => Flow::Next(0),
                    Err(e) => return Err(e),
                }
            }
            Insn::IGet(reg, obj, field_idx)
            | Insn::IGetWide(reg, obj, field_idx)
            | Insn::IGetObj(reg, obj, field_idx)
            | Insn::IPut(reg, obj, field_idx)
            | Insn::IPutWide(reg, obj, field_idx)
            | Insn::IPutObj(reg, obj, field_idx) => {
                let JValue::Obj(id) = f.regs[*obj as usize] else {
                    return Ok(StepOutcome::Throw(JValue::Obj(self.err_npe())));
                };
                let object = id as usize;
                let class = self.arena.objects[object].class;
                let field = self.field_ref(f.dex, *field_idx)?;
                let owner = self.ensure_class_by_desc_id(field.class_desc)?;
                let offset = self
                    .field_offset(owner, field.name, field.ty)
                    .ok_or_else(|| {
                        JvmError::Resolution(format!(
                            "no field {} in {}",
                            self.str_of(field.name),
                            self.class_desc_str(class)
                        ))
                    })? as usize;
                let count = self.arena.objects[object].fields.len();
                if offset >= count {
                    return Err(JvmError::Resolution(format!(
                        "field layout mismatch {}.{} offset={offset} object-fields={count} class-fields={}",
                        self.class_desc_str(class), self.str_of(field.name),
                        self.classes[class as usize].instance_fields.len()
                    )));
                }
                let register = &mut f.regs[*reg as usize];
                if matches!(
                    insn,
                    Insn::IGet(..) | Insn::IGetWide(..) | Insn::IGetObj(..)
                ) {
                    *register = self.arena.objects[object].fields[offset];
                } else {
                    let stored = if matches!(insn, Insn::IPutObj(..)) {
                        self.object_field_value(field.ty, *register)?
                    } else {
                        *register
                    };
                    self.arena.objects[object].fields[offset] = stored;
                }
                Flow::Next(0)
            }
            Insn::Invoke(kind, method_idx, args) => {
                let mref = self.method_ref(f.dex, *method_idx)?;
                let receiver = if *kind == InvokeKind::Static {
                    None
                } else {
                    let r = f.regs[args.reg_at(0) as usize];
                    if self.trace_enabled && !matches!(r, JValue::Obj(_) | JValue::Null) {
                        eprintln!(
                            "DEXTRACE bad-recv {} {} kind={kind:?} reg={:?} regs={:?}",
                            self.class_desc_str(f.class),
                            self.str_of(mref.name),
                            r,
                            &f.regs[..f.regs.len().min(8)]
                        );
                    }
                    if r.is_null_ref() {
                        if self.trace_enabled {
                            eprintln!(
                                "DEXVM_TRACE nullrecv {}.{} on {} reg0={:?}",
                                self.class_desc_str(f.class),
                                self.str_of(mref.name),
                                self.class_desc_str(f.class),
                                r
                            );
                        }
                        return Ok(StepOutcome::Throw(JValue::Obj(self.err_npe())));
                    }
                    Some(r.as_obj())
                };
                let target = match self.resolve_target(*kind, &mref, receiver, f.class) {
                    Err(JvmError::Uncaught(id)) => return Ok(StepOutcome::Throw(JValue::Obj(id))),
                    result => result?,
                };
                if log::log_enabled!(log::Level::Debug)
                    && *kind == InvokeKind::Direct
                    && self.str_of(mref.name) == "<init>"
                {
                    if let JValue::Obj(id) = f.regs[args.reg_at(0) as usize] {
                        let cdesc =
                            self.class_desc_str(self.object_class(JValue::Obj(id)).unwrap_or(0));
                        debug!("DBG CTOR {cdesc} argc={}", args.count);
                    }
                }
                if *kind == InvokeKind::Static {
                    if let Target::Bytecode { class, .. } = &target {
                        self.ensure_class_initialized(*class)?;
                    }
                }
                Flow::Call(*kind, mref, target, *args, next_pc)
            }
            Insn::Unop(op, d, s) => {
                f.regs[*d as usize] = unary(*op, f.regs[*s as usize])?;
                Flow::Next(0)
            }
            Insn::Binop(op, numeric_type, d, a, b) => {
                let right_type = if matches!(op, Binop::Shl | Binop::Shr | Binop::Ushr) {
                    NumericType::Int
                } else {
                    *numeric_type
                };
                let va = numeric_register(f.regs[*a as usize], *numeric_type)?;
                let vb = numeric_register(f.regs[*b as usize], right_type)?;
                match binop(self, *op, va, vb) {
                    Ok(v) => {
                        f.regs[*d as usize] = v;
                        Flow::Next(0)
                    }
                    Err(ex) => return Ok(StepOutcome::Throw(JValue::Obj(ex))),
                }
            }
            Insn::BinopLit(op, d, a, lit) => {
                // rsub-int computes `lit - src`
                let (va, vb) = if *op == crate::dex::insn::LitOp::Rsub {
                    (JValue::Int(*lit), f.regs[*a as usize])
                } else {
                    (f.regs[*a as usize], JValue::Int(*lit))
                };
                match binop(self, op.to_binop(), va, vb) {
                    Ok(v) => {
                        f.regs[*d as usize] = v;
                        Flow::Next(0)
                    }
                    Err(ex) => return Ok(StepOutcome::Throw(JValue::Obj(ex))),
                }
            }
            Insn::Return(v) | Insn::ReturnWide(v) => {
                let method = &self.classes[f.class as usize].methods[f.slot as usize];
                let numeric_type = match self.str_of(method.ret) {
                    "F" => Some(NumericType::Float),
                    "D" => Some(NumericType::Double),
                    "J" => Some(NumericType::Long),
                    "I" | "Z" | "B" | "S" | "C" => Some(NumericType::Int),
                    _ => None,
                };
                let value = f.regs[*v as usize];
                let value = match numeric_type {
                    Some(numeric_type) => numeric_register(value, numeric_type)?,
                    None if value.is_null_ref() => JValue::Null,
                    None => value,
                };
                return Ok(StepOutcome::Ok(Flow::Ret(value)));
            }
            Insn::ReturnVoid => return Ok(StepOutcome::Ok(Flow::Ret(JValue::Null))),
        };
        Ok(StepOutcome::Ok(match out {
            Flow::Next(_) => Flow::Next(next_pc),
            Flow::Call(kind, mref, target, args, _) => {
                Flow::Call(kind, mref, target, args, next_pc)
            }
            other => other,
        }))
    }
}

#[test]
fn overlapping_wide_move_reads_both_words_before_writing() {
    use JValue::{Int, Long, Null};
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let mut frame = Frame {
        class: 0,
        slot: 0,
        dex: 0,
        tries: None,
        pc: 0,
        next_index: 0,
        err_pc: 0,
        result: Null,
        pending_exc: None,
        regs: vec![Long(42), Null, Int(7)],
        decoded: Arc::new(crate::dex::insn::decode_all(&[0x0104]).unwrap()),
    };
    vm.step(&mut frame).unwrap();
    assert_eq!(frame.regs, [Long(42), Long(42), Null]);
}

#[test]
fn null_reference_equality_accepts_literal_zero_only() {
    use JValue::{Int, Null, Obj};
    assert!(jval_eq(&Null, &Int(0)));
    assert!(jval_eq(&Int(0), &Null));
    assert!(!jval_eq(&Int(1), &Null));
    assert!(!jval_eq(&Obj(0), &Null));
}
