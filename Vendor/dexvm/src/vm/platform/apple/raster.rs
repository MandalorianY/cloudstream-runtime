//! Apple text shaping backend. Fonts are scoped to one operation, never
//! registered globally. Contexts borrow only the current raster tile.
use super::*;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
type Ref = *const c_void;
#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}
#[repr(C)]
struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    tx: f64,
    ty: f64,
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCharacters(allocator: Ref, chars: *const u16, n: isize) -> Ref;
    fn CFDataCreate(allocator: Ref, data: *const u8, n: isize) -> Ref;
    fn CFNumberCreate(allocator: Ref, kind: isize, value: Ref) -> Ref;
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        n: isize,
        key_callbacks: Ref,
        value_callbacks: Ref,
    ) -> Ref;
    fn CFAttributedStringCreate(allocator: Ref, text: Ref, attrs: Ref) -> Ref;
    fn CFRelease(value: Ref);
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
}
#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    fn CTFontCreateWithName(name: Ref, size: f64, transform: Ref) -> Ref;
    fn CTFontCreateWithGraphicsFont(font: Ref, size: f64, matrix: Ref, attrs: Ref) -> Ref;
    fn CTFontGetBoundingBox(font: Ref) -> Rect;
    fn CTFontGetAscent(font: Ref) -> f64;
    fn CTFontGetDescent(font: Ref) -> f64;
    fn CTFontGetLeading(font: Ref) -> f64;
    fn CTLineCreateWithAttributedString(text: Ref) -> Ref;
    fn CTLineGetBoundsWithOptions(line: Ref, options: usize) -> Rect;
    fn CTLineGetTypographicBounds(line: Ref, a: *mut f64, d: *mut f64, l: *mut f64) -> f64;
    fn CTLineDraw(line: Ref, ctx: Ref);
    static kCTFontAttributeName: Ref;
    static kCTKernAttributeName: Ref;
}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGDataProviderCreateWithCFData(data: Ref) -> Ref;
    fn CGFontCreateWithDataProvider(provider: Ref) -> Ref;
    fn CGColorSpaceCreateDeviceRGB() -> Ref;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        w: usize,
        h: usize,
        bits: usize,
        stride: usize,
        space: Ref,
        info: u32,
    ) -> Ref;
    fn CGContextConcatCTM(context: Ref, tx: Affine);
    fn CGContextSetTextPosition(ctx: Ref, x: f64, y: f64);
    fn CGContextSetTextDrawingMode(ctx: Ref, mode: i32);
    fn CGContextSetLineWidth(ctx: Ref, width: f64);
    fn CGContextSetShouldAntialias(ctx: Ref, on: bool);
    fn CGContextRelease(ctx: Ref);
}
struct Owned(Ref);
impl Owned {
    fn new(value: Ref) -> Option<Self> {
        if value.is_null() {
            None
        } else {
            Some(Self(value))
        }
    }
    fn string(units: &[u16]) -> Option<Self> {
        // SAFETY: CF copies the supplied UTF-16 slice synchronously.
        unsafe {
            Self::new(CFStringCreateWithCharacters(
                null(),
                units.as_ptr(),
                units.len() as isize,
            ))
        }
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: only non-null +1 Create results enter Owned.
        unsafe { CFRelease(self.0) }
    }
}
fn font(vm: &mut Vm, paint: JValue) -> Result<(Owned, f64), NatErr> {
    require_payload!(vm, paint => Native::Paint { text_size, .. });
    let size = *text_size as f64;
    if !size.is_finite() || size <= 0. || size > 4096. {
        return Err(iae(vm, "invalid font size"));
    }
    let face = field(vm, paint, "typeface");
    let asset = field(vm, face, "assetName");
    let style = field(vm, face, "style").as_int() as usize & 3;
    let family = field(vm, face, "family");
    let name = if family.is_null_ref() {
        String::new()
    } else {
        jstr(vm, family)?
    };
    let value = if !asset.is_null_ref() {
        let path = jstr(vm, asset)?;
        if path.split('/').any(|s| matches!(s, "" | "." | "..")) || path.contains([':', '\\']) {
            return Err(iae(vm, "invalid font asset"));
        }
        let bytes = vm
            .read_resource(&format!("assets/{path}"))
            .map_err(nat_fatal)?
            .ok_or_else(|| iae(vm, "font not found"))?;
        // SAFETY: each Create call retains or copies its inputs. No registration.
        unsafe {
            Owned::new(CFDataCreate(null(), bytes.as_ptr(), bytes.len() as isize))
                .and_then(|d| Owned::new(CGDataProviderCreateWithCFData(d.0)))
                .and_then(|p| Owned::new(CGFontCreateWithDataProvider(p.0)))
                .and_then(|f| Owned::new(CTFontCreateWithGraphicsFont(f.0, size, null(), null())))
        }
    } else {
        let family = match name.as_str() {
            "serif" => [
                "TimesNewRomanPSMT",
                "TimesNewRomanPS-BoldMT",
                "TimesNewRomanPS-ItalicMT",
                "TimesNewRomanPS-BoldItalicMT",
            ],
            "monospace" => [
                "Menlo-Regular",
                "Menlo-Bold",
                "Menlo-Italic",
                "Menlo-BoldItalic",
            ],
            _ => [
                "Helvetica",
                "Helvetica-Bold",
                "Helvetica-Oblique",
                "Helvetica-BoldOblique",
            ],
        };
        let name = Owned::string(&family[style].encode_utf16().collect::<Vec<_>>())
            .ok_or_else(|| iae(vm, "font name"))?;
        // SAFETY: name is a live CFString, no transform.
        unsafe { Owned::new(CTFontCreateWithName(name.0, size, null())) }
    };
    Ok((value.ok_or_else(|| iae(vm, "invalid font"))?, size))
}
pub(super) struct Line {
    line: Owned,
    width: f64,
    x: f64,
    y: f64,
}
impl Line {
    fn new(vm: &mut Vm, paint: JValue, text: &[u16]) -> Result<Self, NatErr> {
        if text.len() > 16384 {
            return Err(iae(vm, "text line exceeds raster budget"));
        }
        let (font, size) = font(vm, paint)?;
        let spacing = float_of(vm, field(vm, paint, "spacing")) as f64 * size;
        if !spacing.is_finite() {
            return Err(iae(vm, "invalid spacing"));
        }
        let string = Owned::string(text).ok_or_else(|| iae(vm, "invalid text"))?;
        // SAFETY: the retained dictionary callbacks own the exact CF objects; the
        // line keeps the attributed text alive after these local references drop.
        unsafe {
            let kern = Owned::new(CFNumberCreate(null(), 6, (&spacing as *const f64).cast()))
                .ok_or_else(|| iae(vm, "invalid kern"))?;
            let keys = [kCTFontAttributeName, kCTKernAttributeName];
            let values = [font.0, kern.0];
            let attrs = Owned::new(CFDictionaryCreate(
                null(),
                keys.as_ptr(),
                values.as_ptr(),
                if spacing == 0. { 1 } else { 2 },
                (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
                (&raw const kCFTypeDictionaryValueCallBacks).cast(),
            ))
            .ok_or_else(|| iae(vm, "font attributes"))?;
            let attributed = Owned::new(CFAttributedStringCreate(null(), string.0, attrs.0))
                .ok_or_else(|| iae(vm, "text attributes"))?;
            let line = Owned::new(CTLineCreateWithAttributedString(attributed.0))
                .ok_or_else(|| iae(vm, "text shaping"))?;
            let width = CTLineGetTypographicBounds(line.0, null_mut(), null_mut(), null_mut());
            Ok(Self {
                line,
                width,
                x: 0.,
                y: 0.,
            })
        }
    }
    pub(super) fn extent(&self, tx: Transform, pad: f32) -> [i32; 4] {
        // SAFETY: the retained line owns its runs and glyph positions.
        let b = unsafe { CTLineGetBoundsWithOptions(self.line.0, 1 << 3) };
        let (x, y, w, h) = (
            (self.x + b.x) as f32,
            (self.y - b.y - b.h) as f32,
            b.w as f32,
            b.h as f32,
        );
        let mut path = PathBuilder::new();
        path.rect(x, y, w, h);
        super::extent(&path.finish(), tx, pad + 2.).unwrap_or([0; 4])
    }
    pub(super) fn draw(
        &self,
        data: &mut [u32],
        w: i32,
        h: i32,
        tx: Transform,
        style: i32,
        width: f32,
        aa: bool,
    ) -> bool {
        if w <= 0 || h <= 0 || data.len() != w as usize * h as usize {
            return false;
        }
        // SAFETY: the matching 32-bit little-endian ARGB tile remains exclusively
        // borrowed until the context is released. Core Text uses a y-up baseline.
        unsafe {
            let Some(space) = Owned::new(CGColorSpaceCreateDeviceRGB()) else {
                return false;
            };
            let ctx = CGBitmapContextCreate(
                data.as_mut_ptr().cast(),
                w as usize,
                h as usize,
                8,
                w as usize * 4,
                space.0,
                2 | (2 << 12),
            );
            if ctx.is_null() {
                return false;
            }
            let [a, b, c, d, x, y] = tx.to_array().map(f64::from);
            CGContextConcatCTM(
                ctx,
                Affine {
                    a,
                    b: -b,
                    c: -c,
                    d,
                    tx: a * self.x + c * self.y + x,
                    ty: h as f64 - b * self.x - d * self.y - y,
                },
            );
            CGContextSetShouldAntialias(ctx, aa);
            CGContextSetTextDrawingMode(ctx, style);
            CGContextSetLineWidth(ctx, if width > 0. { width as f64 } else { 1. });
            CGContextSetTextPosition(ctx, 0., 0.);
            CTLineDraw(self.line.0, ctx);
            CGContextRelease(ctx);
            true
        }
    }
}
fn metrics(vm: &mut Vm, a: &[JValue]) -> R {
    let (font, _) = font(vm, a[0])?;
    let metrics = opaque_object(vm, "Landroid/graphics/Paint$FontMetrics;")?;
    // SAFETY: all measurements use the live CTFont from font().
    let values = unsafe {
        let b = CTFontGetBoundingBox(font.0);
        [
            -(b.y + b.h),
            -CTFontGetAscent(font.0),
            CTFontGetDescent(font.0),
            -b.y,
            CTFontGetLeading(font.0),
        ]
    };
    for (name, v) in ["top", "ascent", "descent", "bottom", "leading"]
        .into_iter()
        .zip(values)
    {
        set(vm, metrics, name, JValue::Float(v as f32))?;
    }
    Ok(metrics)
}
fn units(vm: &mut Vm, v: JValue) -> Result<Vec<u16>, NatErr> {
    let text = jstr(vm, v)?;
    if text.len() > 65536 {
        return Err(iae(vm, "text too large"));
    }
    Ok(text.encode_utf16().collect())
}
fn measure(vm: &mut Vm, a: &[JValue]) -> R {
    let text = units(vm, a[1])?;
    Ok(JValue::Float(Line::new(vm, a[0], &text)?.width as f32))
}
fn text_bounds(vm: &mut Vm, a: &[JValue]) -> R {
    let text = units(vm, a[1])?;
    let Some(part) = text.get(a[2].as_int() as usize..a[3].as_int() as usize) else {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IndexOutOfBoundsException;",
            "invalid text range",
        ));
    };
    if a[4].is_null_ref() {
        return Err(npe(vm));
    }
    let line = Line::new(vm, a[0], part)?;
    // SAFETY: 1 << 3 requests the glyph path bounds in line coordinates.
    let b = unsafe { CTLineGetBoundsWithOptions(line.line.0, 1 << 3) };
    let edges = [
        b.x.floor(),
        (-b.y - b.h).floor(),
        (b.x + b.w).ceil(),
        (-b.y).ceil(),
    ]
    .map(|n| JValue::Int(if n.is_finite() { n as i32 } else { 0 }));
    rect_set(vm, &[a[4], edges[0], edges[1], edges[2], edges[3]])
}
fn draw_text(vm: &mut Vm, a: &[JValue]) -> R {
    let text = units(vm, a[1])?;
    let paint = a[4];
    let mut line = Line::new(vm, paint, &text)?;
    line.x = float_of(vm, a[2]) as f64
        - match field(vm, paint, "align").as_int() {
            1 => line.width / 2.,
            2 => line.width,
            _ => 0.,
        };
    line.y = float_of(vm, a[3]) as f64;
    if !line.x.is_finite() || !line.y.is_finite() {
        return Ok(JValue::Null);
    }
    require_payload!(vm, paint => Native::Paint { style, stroke_width, color, .. });
    let (style, width, color) = (*style, *stroke_width, *color as u32);
    let brush = Brush::paint(vm, a[0], paint, color)?;
    render(vm, a[0], Coverage::Text(line), paint, style, width, brush)
}
const FACE: &str = "Landroid/graphics/Typeface;";
fn create(vm: &mut Vm, a: &[JValue], named: bool) -> R {
    let face = alloc(vm, FACE, Native::Opaque)?;
    set(vm, face, "style", JValue::Int(a[1].as_int() & 3))?;
    let family = if named {
        a[0]
    } else {
        field(vm, a[0], "family")
    };
    set(vm, face, "family", family)?;
    if !named {
        let asset = field(vm, a[0], "assetName");
        set(vm, face, "assetName", asset)?;
    }
    Ok(face)
}
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [FACE]
        static "create" "(Ljava/lang/String;I)Landroid/graphics/Typeface;" => |vm, a| create(vm, a, true);
        static "create" "(Landroid/graphics/Typeface;I)Landroid/graphics/Typeface;" => |vm, a| create(vm, a, false);
    [PAINT]
        instance "getFontMetrics" "()Landroid/graphics/Paint$FontMetrics;" => metrics;
        instance "measureText" "(Ljava/lang/String;)F" => measure;
        instance "getTextBounds" "(Ljava/lang/String;IILandroid/graphics/Rect;)V" => text_bounds;
    [CANVAS] instance "drawText" "(Ljava/lang/String;FFLandroid/graphics/Paint;)V" => draw_text;
};

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageDestinationCreateWithData(data: Ref, kind: Ref, count: usize, options: Ref) -> Ref;
    fn CGImageDestinationAddImage(destination: Ref, image: Ref, properties: Ref);
    fn CGImageDestinationFinalize(destination: Ref) -> bool;
    static kCGImageDestinationLossyCompressionQuality: Ref;
}
unsafe extern "C" {
    fn CFDataCreateMutable(allocator: Ref, capacity: isize) -> Ref;
    fn CFDataGetLength(data: Ref) -> isize;
    fn CFDataGetBytePtr(data: Ref) -> *const u8;
    fn CGImageCreate(
        w: usize,
        h: usize,
        bpc: usize,
        bpp: usize,
        stride: usize,
        space: Ref,
        info: u32,
        provider: Ref,
        decode: Ref,
        interpolate: bool,
        intent: i32,
    ) -> Ref;
}
pub(in super::super) fn jpeg(pixels: &[u32], w: usize, h: usize, quality: i32) -> Option<Vec<u8>> {
    if w.checked_mul(h)? != pixels.len() || pixels.is_empty() {
        return None;
    }
    let kind = Owned::string(&"public.jpeg".encode_utf16().collect::<Vec<_>>())?;
    let q = f64::from(quality) / 100.;
    // SAFETY: CFData copies all w*h ARGB words. The 32-bit little-endian
    // skip-first format ignores alpha without changing the source bitmap.
    unsafe {
        let raw = Owned::new(CFDataCreate(
            null(),
            pixels.as_ptr().cast(),
            std::mem::size_of_val(pixels) as isize,
        ))?;
        let provider = Owned::new(CGDataProviderCreateWithCFData(raw.0))?;
        let space = Owned::new(CGColorSpaceCreateDeviceRGB())?;
        let image = Owned::new(CGImageCreate(
            w,
            h,
            8,
            32,
            w * 4,
            space.0,
            6 | (2 << 12),
            provider.0,
            null(),
            false,
            0,
        ))?;
        let data = Owned::new(CFDataCreateMutable(null(), 0))?;
        let destination = Owned::new(CGImageDestinationCreateWithData(data.0, kind.0, 1, null()))?;
        let number = Owned::new(CFNumberCreate(null(), 6, (&q as *const f64).cast()))?;
        let key = kCGImageDestinationLossyCompressionQuality;
        let options = Owned::new(CFDictionaryCreate(
            null(),
            &key,
            &number.0,
            1,
            (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
            (&raw const kCFTypeDictionaryValueCallBacks).cast(),
        ))?;
        CGImageDestinationAddImage(destination.0, image.0, options.0);
        if !CGImageDestinationFinalize(destination.0) {
            return None;
        }
        let len = usize::try_from(CFDataGetLength(data.0)).ok()?;
        let ptr = CFDataGetBytePtr(data.0);
        if ptr.is_null() || !(1..=MAX_GUEST_BYTE_BUFFER).contains(&len) {
            return None;
        }
        Some(std::slice::from_raw_parts(ptr, len).to_vec())
    }
}
