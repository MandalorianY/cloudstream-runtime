use super::*;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};

#[repr(C)]
struct Row {
    start: f64,
    end: f64,
    offset: usize,
    length: usize,
}
#[repr(C)]
struct Track {
    cues: *const Row,
    count: usize,
    text: *const u8,
    bytes: usize,
}
const MAX_CUES: usize = 100_000;
unsafe fn span<'a, T>(ptr: *const T, n: usize, max: usize) -> Option<&'a [T]> {
    if n == 0 {
        return Some(&[]);
    }
    if ptr.is_null() || n > max {
        return None;
    }
    Some(std::slice::from_raw_parts(ptr, n))
}
impl Track {
    unsafe fn read(&self) -> Option<Vec<Cue>> {
        let text = span(self.text, self.bytes, 8 * 1024 * 1024)?;
        let mut remaining = text.len();
        span(self.cues, self.count, MAX_CUES)?
            .iter()
            .map(|row| {
                remaining = remaining.checked_sub(row.length)?;
                let bytes = text.get(row.offset..row.offset.checked_add(row.length)?)?;
                Some(Cue {
                    start: row.start,
                    end: row.end,
                    text: std::str::from_utf8(bytes).ok()?.into(),
                })
            })
            .collect()
    }
}
fn checked(f: impl FnOnce() -> Option<()>) -> bool {
    matches!(catch_unwind(AssertUnwindSafe(f)), Ok(Some(())))
}

#[no_mangle]
unsafe extern "C" fn ss_analyze(
    s: Track,
    r: Track,
    d: f64,
    mode: i32,
    cancel: Option<extern "C" fn() -> bool>,
    out: *mut Evidence,
) -> bool {
    checked(|| {
        let cancelled = || cancel.is_some_and(|f| f());
        if cancelled() || !d.is_finite() || d <= 0.0 {
            return None;
        }
        let mode = match mode {
            0 => Mode::Text,
            1 => Mode::Automatic,
            2 => Mode::Timing,
            3 => Mode::Speech,
            4 => Mode::Pauses,
            _ => return None,
        };
        let (s, r) = (s.read()?, r.read()?);
        let result = if mode == Mode::Automatic {
            evaluate(&s, &r, d, &cancelled)
        } else {
            Evidence {
                fit: estimate(&s, &r, d, mode, &cancelled).unwrap_or_default(),
                ..Evidence::default()
            }
        };
        if cancelled() || out.is_null() {
            return None;
        }
        out.write(result);
        Some(())
    })
}
#[no_mangle]
unsafe extern "C" fn ss_consensus(
    ptr: *const Evidence,
    n: usize,
    d: f64,
    embedded: bool,
    out: *mut Alignment,
) -> bool {
    checked(|| {
        if out.is_null() {
            return None;
        }
        out.write(consensus(span(ptr, n, 512)?, d, embedded)?);
        Some(())
    })
}
#[no_mangle]
unsafe extern "C" fn ss_correct(f: *const Alignment, rows: *mut Row, n: usize) -> bool {
    checked(|| {
        let f = f.as_ref()?;
        if n == 0 {
            return Some(());
        }
        if n > MAX_CUES || rows.is_null() || f.count > 15 || f.rate <= 0.0 {
            return None;
        }
        for row in std::slice::from_raw_parts_mut(rows, n) {
            (row.start, row.end) = f.correct(row.start, row.end).unwrap_or_default();
        }
        Some(())
    })
}
#[no_mangle]
unsafe extern "C" fn ss_video_time(f: *const Alignment, t: f64) -> f64 {
    f.as_ref().map_or(f64::NAN, |f| f.video_time(t))
}
#[no_mangle]
unsafe extern "C" fn ss_agrees(a: *const Alignment, b: *const Alignment, d: f64) -> bool {
    a.as_ref()
        .zip(b.as_ref())
        .is_some_and(|(a, b)| a.agrees(b, d))
}
#[no_mangle]
unsafe extern "C" fn ss_add_edit(f: *mut Alignment, e: Edit) -> bool {
    let Some(f) = f.as_mut().filter(|f| f.count < 15) else {
        return false;
    };
    f.edits[f.count] = e;
    f.count += 1;
    true
}
type Emit = extern "C" fn(*mut c_void, f64, f64, *const u8, usize);
#[no_mangle]
unsafe extern "C" fn ss_parse(
    bytes: *const u8,
    n: usize,
    ctx: *mut c_void,
    emit: Option<Emit>,
) -> bool {
    checked(|| {
        let emit = emit?;
        for cue in parse(span(bytes, n, parser::MAX_STYLED_BYTES)?)? {
            emit(ctx, cue.start, cue.end, cue.text.as_ptr(), cue.text.len());
        }
        Some(())
    })
}

impl TryFrom<i32> for Request {
    type Error = ();
    fn try_from(value: i32) -> Result<Self, ()> {
        match value {
            1 => Ok(Self::File),
            2 => Ok(Self::Embedded),
            3 => Ok(Self::Providers),
            4 => Ok(Self::Speech),
            5 => Ok(Self::Bridges),
            6 => Ok(Self::Pauses),
            _ => Err(()),
        }
    }
}

#[no_mangle]
extern "C" fn ss_start(explicit_file: bool) -> i32 {
    Request::start(explicit_file) as i32
}

#[no_mangle]
unsafe extern "C" fn ss_process(
    request: i32,
    source: Track,
    input: Track,
    transcript: *const Track,
    duration: f64,
    cancel: Option<extern "C" fn() -> bool>,
    out: *mut Evidence,
    retain: *mut bool,
) -> bool {
    checked(|| {
        let request = Request::try_from(request).ok()?;
        let cancelled = || cancel.is_some_and(|f| f());
        if cancelled() || out.is_null() || retain.is_null() {
            return None;
        }
        let words = if request == Request::Bridges {
            Some(transcript.as_ref()?.read()?)
        } else {
            None
        };
        let item = request.analyze(
            &source.read()?,
            &input.read()?,
            words.as_deref(),
            duration,
            &cancelled,
        )?;
        retain.write(request.retain(&item));
        out.write(item);
        Some(())
    })
}

#[no_mangle]
unsafe extern "C" fn ss_next(
    request: i32,
    items: *const Evidence,
    count: usize,
    duration: f64,
    out: *mut Alignment,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let request = Request::try_from(request).ok()?;
        let out = out.as_mut()?;
        *out = Alignment::default();
        Some(match request.complete(span(items, count, 512)?, duration) {
            std::ops::ControlFlow::Break(fit) => {
                *out = fit.unwrap_or_default();
                0
            }
            std::ops::ControlFlow::Continue(next) => next as i32,
        })
    }))
    .ok()
    .flatten()
    .unwrap_or(-1)
}
