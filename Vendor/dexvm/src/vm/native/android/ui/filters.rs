//! TextView replacements pass through InputFilters before observer callbacks.
//! Android offsets and length limits use UTF-16, not UTF-8 bytes.
use super::*;
use JValue::{Int, Null};

pub(super) fn set_filters(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(iae(vm, "null input filters"));
    }
    require_payload!(vm,a[1]=>Native::Array(ArrayData::Obj(filters)));
    if filters.len() > 64 {
        return Err(iae(vm, "input filter limit"));
    }
    widget_state::store(vm, a, "filters")
}

pub(super) fn get_filters(vm: &mut Vm, a: &[JValue]) -> R {
    let filters = widget_state::read(vm, a, "filters")?;
    if !filters.is_null_ref() {
        return Ok(filters);
    }
    let filters = alloc_arr(vm, "Landroid/text/InputFilter;", 0, || {
        ArrayData::Obj(vec![])
    })?;
    widget_state::store(vm, &[a[0], filters], "filters")?;
    Ok(filters)
}

impl Vm {
    /// Apply a full replacement for both VM widgets and projected settings controls.
    pub fn filter_android_text(&mut self, view: JValue, mut value: JValue) -> R {
        let filters = self
            .instance_field(view.as_obj(), "filters")
            .unwrap_or(Null);
        if filters.is_null_ref() {
            return Ok(value);
        }
        require_payload!(self,filters=>Native::Array(ArrayData::Obj(items)));
        if items.len() > 64 {
            return Err(iae(self, "input filter limit"));
        }
        if items.is_empty() {
            return Ok(value);
        }
        let items = items.clone();
        self.retain_native_values(&items);
        let empty = alloc(
            self,
            "Landroid/text/SpannableString;",
            Native::StyledText {
                text: String::new(),
                spans: vec![],
            },
        )?;
        self.retain_native_values(&[empty]);
        if value.is_null_ref() {
            value = new_str(self, "");
        }
        for item in items {
            self.check_coroutine_deadlines()?;
            let len = u16len(&charseq_of(self, value)?) as i32;
            let filtered = inv_virt(
                self,
                item,
                "filter",
                "(Ljava/lang/CharSequence;IILandroid/text/Spanned;II)Ljava/lang/CharSequence;",
                &[value, Int(0), Int(len), empty, Int(0), Int(0)],
            )?;
            if !filtered.is_null_ref() {
                value = filtered;
            }
        }
        Ok(value)
    }
}

pub(super) fn length_filter(vm: &mut Vm, a: &[JValue]) -> R {
    let source = u16(&charseq_of(vm, a[1])?);
    let dest = u16len(&charseq_of(vm, a[4])?);
    let (begin, end) = (a[2].as_int() as usize, a[3].as_int() as usize);
    let (start, stop) = (a[5].as_int() as usize, a[6].as_int() as usize);
    let Some(slice) = source.get(begin..end) else {
        return Err(ioobe(vm, a[3].as_int()));
    };
    if start > stop || stop > dest {
        return Err(ioobe(vm, a[6].as_int()));
    }
    let max = widget_state::read(vm, a, "max")?.as_int().max(0) as usize;
    let mut keep = max.saturating_sub(dest - (stop - start));
    if keep == 0 {
        return Ok(new_str(vm, ""));
    }
    if keep >= slice.len() {
        return Ok(Null);
    }
    if (0xd800..=0xdbff).contains(&slice[keep - 1]) {
        keep -= 1;
    }
    Ok(new_str(vm, &u16str(&slice[..keep])))
}
