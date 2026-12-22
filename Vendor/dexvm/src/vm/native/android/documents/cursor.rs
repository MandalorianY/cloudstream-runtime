//! Bounded, immutable projection snapshot. List layout is position, width,
//! column names, then the projected rows. Guest strings are traced by List.
use super::*;
const COLUMNS: [&str; 5] = [
    "document_id",
    "_display_name",
    "mime_type",
    "_size",
    "last_modified",
];

pub(in super::super) fn query(vm: &mut Vm, a: &[JValue]) -> R {
    if a[3..].iter().any(|v| !v.is_null_ref()) {
        return Err(uoe(vm, "Document selection or sorting"));
    }
    let (doc, children) = resolve(vm, a[1], true, READ)?;
    let projection = if a[2].is_null_ref() {
        COLUMNS.to_vec()
    } else {
        require_payload!(vm,a[2]=>Native::Array(ArrayData::Obj(cols)));
        if cols.is_empty() || cols.len() > 16 {
            return Err(iae(vm, "Invalid document projection"));
        }
        let mut out = vec![];
        for col in cols.clone() {
            let name = jstr(vm, col)?;
            out.push(
                *COLUMNS
                    .iter()
                    .find(|c| **c == name)
                    .ok_or_else(|| iae(vm, "Unknown document column"))?,
            );
        }
        out
    };
    let mut data = vec![JValue::Int(-1), JValue::Int(projection.len() as i32)];
    for &key in &projection {
        let v = vm.alloc_string(key);
        vm.retain_native_values(&[v]);
        data.push(v)
    }
    let mut rows = vec![];
    if children {
        for item in fs::read_dir(&doc.path).map_err(|_| ioe(vm, "Cannot list documents"))? {
            if rows.len() >= 256 {
                return Err(ioe(vm, "Document limit"));
            }
            let entry = item.map_err(|_| ioe(vm, "Unreadable document"))?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| ioe(vm, "Invalid filename"))?;
            rows.push(doc.child(vm, &name)?);
        }
        rows.sort_by(|a, b| a.id.cmp(&b.id));
    } else {
        rows.push(doc)
    }
    for row in rows {
        let meta = fs::symlink_metadata(&row.path).map_err(|_| fnf(vm, "Document missing"))?;
        if !meta.is_file() && !meta.is_dir() {
            return Err(denied(vm));
        }
        for &key in &projection {
            let val = match key {
                "document_id" => vm.alloc_string(&row.id),
                "_display_name" => vm.alloc_string(row.id.rsplit('/').next().unwrap_or_default()),
                "mime_type" => vm.alloc_string(if meta.is_dir() {
                    DIR
                } else {
                    "application/octet-stream"
                }),
                "_size" => JValue::Long(meta.len() as i64),
                _ => JValue::Long(
                    meta.modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |t| t.as_millis() as i64),
                ),
            };
            vm.retain_native_values(&[val]);
            data.push(val)
        }
    }
    alloc(vm, "Landroid/database/Cursor;", Native::List(data))
}
pub(in super::super) fn close(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(mut vm,a[0]=>Native::List(values));
    values.clear();
    Ok(JValue::Null)
}
pub(in super::super) fn next(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(mut vm,a[0]=>Native::List(values));
    if values.len() < 3
        || !(1..=16).contains(&values[1].as_int())
        || values.len() < 2 + values[1].as_int() as usize
    {
        return Err(iae(vm, "Cursor closed"));
    }
    let pos = values[0].as_int().saturating_add(1);
    values[0] = JValue::Int(pos);
    Ok(JValue::Int(
        ((pos as usize) < (values.len() - 2) / (values[1].as_int() as usize) - 1).into(),
    ))
}
pub(in super::super) fn index(vm: &mut Vm, a: &[JValue]) -> R {
    let name = jstr(vm, a[1])?;
    require_payload!(vm,a[0]=>Native::List(values));
    if values.len() < 3
        || !(1..=16).contains(&values[1].as_int())
        || values.len() < 2 + values[1].as_int() as usize
    {
        return Err(iae(vm, "Cursor closed"));
    }
    Ok(JValue::Int(
        values[2..]
            .iter()
            .take(values[1].as_int() as usize)
            .position(|v| peek_str(vm, *v) == Some(&name))
            .map_or(-1, |i| i as i32),
    ))
}
pub(in super::super) fn value(vm: &mut Vm, a: &[JValue], number: bool) -> R {
    require_payload!(vm,a[0]=>Native::List(values));
    if values.len() < 3
        || !(1..=16).contains(&values[1].as_int())
        || values.len() < 2 + values[1].as_int() as usize
    {
        return Err(iae(vm, "Cursor closed"));
    }
    let row = values[0].as_int();
    let width = values[1].as_int();
    let index = a[1].as_int();
    if row < 0 || row > 256 || !(0..width).contains(&index) {
        return Err(iae(vm, "Invalid cursor position"));
    }
    let Some(&v) = values.get((2 + (row + 1) * width + index) as usize) else {
        return Err(iae(vm, "Invalid cursor position"));
    };
    match (number, v) {
        (true, JValue::Long(_)) => Ok(v),
        (true, _) => jstr(vm, v)?
            .parse()
            .map(JValue::Long)
            .map_err(|_| iae(vm, "Not numeric")),
        (false, JValue::Long(n)) => Ok(vm.alloc_owned_string(n.to_string())),
        _ => Ok(v),
    }
}
