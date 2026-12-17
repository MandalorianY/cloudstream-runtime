//! Headless Bitmap, Canvas, Paint, Rect and BitmapFactory compatibility.
//! PNG uses the portable codec; Apple JPEG export uses Image I/O.

use super::*;
pub(crate) mod raster;
use crate::vm::native::output_stream_append;

fn bitmap_parts(vm: &mut Vm, v: JValue) -> Result<(i32, i32, Vec<u32>), NatErr> {
    match payload(vm, v) {
        Some(Native::Bitmap {
            width,
            height,
            pixels,
        }) => Ok((*width, *height, pixels.clone())),
        _ => Err(npe(vm)),
    }
}

fn bitmap_alloc(vm: &mut Vm, width: i32, height: i32, pixels: Vec<u32>) -> R {
    alloc(
        vm,
        "Landroid/graphics/Bitmap;",
        Native::Bitmap {
            width,
            height,
            pixels,
        },
    )
}

pub(crate) fn bitmap_get_pixel(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Bitmap { width, height, pixels });
    let (width, height) = (*width, *height);
    let x = int_of(vm, args[1]);
    let y = int_of(vm, args[2]);
    if x < 0 || y < 0 || x >= width || y >= height {
        return Err(aioobe(vm, x.max(y), width.max(height).max(1)));
    }
    Ok(JValue::Int(pixels[(y * width + x) as usize] as i32))
}

// Borrow both stores for the transfer. A one-pixel operation must not
// snapshot an entire bitmap or clone the caller's array.
fn transfer_pixels<const WRITE: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let (width, height) = require_payload!(vm, args[0] =>
        Native::Bitmap { width, height, .. } => (*width, *height));
    let [offset, stride, x, y, w, h] = std::array::from_fn(|i| int_of(vm, args[i + 2]));
    if offset < 0
        || stride <= 0
        || w < 0
        || h < 0
        || x < 0
        || y < 0
        || x > width - w
        || y > height - h
    {
        return Err(iae(vm, "pixel region out of bounds"));
    }
    let (Some(Native::Bitmap { pixels, .. }), Some(Native::Array(ArrayData::Int(vals)))) =
        payload_mut_two(vm, args[0], args[1])
    else {
        return Err(npe(vm));
    };
    // Validate the entire source before changing any bitmap pixels.
    let last = i64::from(offset) + i64::from(h - 1) * i64::from(stride) + i64::from(w - 1);
    if WRITE && last >= vals.len() as i64 {
        return Err(iae(vm, "setPixels source too small"));
    }
    for row in 0..h {
        let start = ((y + row) * width + x) as usize;
        let base = offset as usize + row as usize * stride as usize;
        for (col, pixel) in pixels[start..start + w as usize].iter_mut().enumerate() {
            let Some(slot) = vals.get_mut(base + col) else {
                return Err(iae(vm, "getPixels destination too small"));
            };
            if WRITE {
                *pixel = *slot as u32;
            } else {
                *slot = *pixel as i32;
            }
        }
    }
    Ok(JValue::Null)
}

pub(crate) fn bitmap_erase_color(vm: &mut Vm, args: &[JValue]) -> R {
    let color = int_of(vm, args[1]) as u32;
    require_payload!(mut vm, args[0] => Native::Bitmap { pixels, .. });
    pixels.fill(color);
    Ok(JValue::Null)
}

pub(crate) fn bitmap_create_empty(vm: &mut Vm, args: &[JValue]) -> R {
    let width = int_of(vm, args[0]);
    let height = int_of(vm, args[1]);
    if width <= 0 || height <= 0 {
        return Err(iae(vm, "width and height must be > 0"));
    }
    let Some(count) = (width as usize).checked_mul(height as usize) else {
        return Err(bitmap_allocation_error(vm));
    };
    vm.check_coroutine_deadlines()?;
    if vm.check_array_allocation("I", count).is_err() {
        return Err(bitmap_allocation_error(vm));
    }
    bitmap_alloc(vm, width, height, vec![0; count])
}

fn bitmap_allocation_error(vm: &mut Vm) -> NatErr {
    guest_exception(
        vm,
        "Ljava/lang/OutOfMemoryError;",
        "bitmap exceeds available memory",
    )
}

pub(crate) fn bitmap_crop(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Bitmap { width, height, pixels });
    let (width, height) = (*width, *height);
    let x = int_of(vm, args[1]);
    let y = int_of(vm, args[2]);
    let w = int_of(vm, args[3]);
    let h = int_of(vm, args[4]);
    if x < 0 || y < 0 || w < 0 || h < 0 || x > width - w || y > height - h {
        return Err(iae(vm, "crop region out of bounds"));
    }
    let mut cropped = Vec::with_capacity((w * h) as usize);
    for row in 0..h {
        let start = ((y + row) * width + x) as usize;
        cropped.extend_from_slice(&pixels[start..start + w as usize]);
    }
    bitmap_alloc(vm, w, h, cropped)
}

pub(crate) fn bitmap_compress(vm: &mut Vm, args: &[JValue]) -> R {
    let quality = args[2].as_int();
    if !(0..=100).contains(&quality) {
        return Err(iae(vm, "quality must be in 0..100"));
    }
    let format = match payload(vm, args[1]) {
        Some(Native::Enum { ordinal, .. }) => *ordinal,
        _ => match args[1] {
            JValue::Int(i) => i,
            _ => return Err(npe(vm)),
        },
    };
    require_payload!(vm, args[0] => Native::Bitmap { width, height, pixels });
    if *width <= 0 || *height <= 0 || *width as usize * *height as usize != pixels.len() {
        return Ok(JValue::Int(0));
    }
    if vm
        .execution
        .check_allocation(pixels.len().saturating_mul(8))
        .is_err()
    {
        return Err(bitmap_allocation_error(vm));
    }
    let encoded = match format {
        #[cfg(vm_graphics)]
        0 => raster::apple::jpeg(pixels, *width as usize, *height as usize, quality),
        1 => {
            let mut rgba = Vec::with_capacity(pixels.len() * 4);
            for &px in pixels {
                rgba.extend_from_slice(&px.rotate_left(8).to_be_bytes());
            }
            png_encode_rgba(*width as u32, *height as u32, &rgba).ok()
        }
        // Never label raw pixels as a compressed image.
        _ => None,
    };
    let Some(encoded) = encoded else {
        return Ok(JValue::Int(0));
    };
    output_stream_append(vm, args[3], &encoded)?;
    Ok(JValue::Int(1))
}

fn png_encode_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

/// Decode PNG or JPEG bytes to RGBA. Returns
/// `(width, height, rgba)` or an error string.
fn decode_image_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return png_decode_rgba(bytes);
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return jpeg_decoded_zune(bytes);
    }
    Err("unsupported image format".into())
}

fn png_decode_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let size = reader
        .output_buffer_size()
        .ok_or("PNG dimensions overflow")?;
    let mut pixels = vec![0; size];
    let frame = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
    pixels.truncate(frame.buffer_size());
    let rgba = match frame.color_type {
        png::ColorType::Rgba => pixels,
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(pixels.len() * 2);
            for &[gray, alpha] in pixels.as_chunks::<2>().0 {
                out.extend_from_slice(&[gray, gray, gray, alpha]);
            }
            out
        }
        _ => return Err("unexpected PNG color type after expansion".into()),
    };
    Ok((frame.width, frame.height, rgba))
}

fn jpeg_decoded_zune(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    use zune_jpeg::zune_core::options::DecoderOptions;
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(zune_jpeg::zune_core::colorspace::ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(
        zune_jpeg::zune_core::bytestream::ZCursor::new(bytes),
        options,
    );
    let data = decoder.decode().map_err(|e| e.to_string())?;
    let info = decoder.info().ok_or("jpeg: no info")?;
    Ok((u32::from(info.width), u32::from(info.height), data))
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut pos = 2usize;
    while pos + 4 <= bytes.len() {
        if bytes[pos] != 0xFF {
            pos += 1;
            continue;
        }
        let marker = bytes[pos + 1];
        if marker == 0xD8 || marker == 0xD9 {
            return None;
        }
        if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            if pos + 9 <= bytes.len() {
                let height = u16::from_be_bytes([bytes[pos + 5], bytes[pos + 6]]) as u32;
                let width = u16::from_be_bytes([bytes[pos + 7], bytes[pos + 8]]) as u32;
                return Some((width, height));
            }
            return None;
        }
        if marker == 0x01 || matches!(marker, 0xD0..=0xD7) {
            pos += 2;
            continue;
        }
        let len = u16::from_be_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
        if len < 2 {
            return None;
        }
        pos += 2 + len;
    }
    None
}

fn webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    if bytes.len() >= 34 && &bytes[12..16] == b"VP8 " {
        let width = u16::from_le_bytes([bytes[26], bytes[27]]) as u32 & 0x3FFF;
        let height = u16::from_le_bytes([bytes[28], bytes[29]]) as u32 & 0x3FFF;
        return Some((width, height));
    }
    if bytes.len() >= 25 && &bytes[12..16] == b"VP8L" {
        let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
        let width = (bits & 0x3FFF) + 1;
        let height = ((bits >> 14) & 0x3FFF) + 1;
        return Some((width, height));
    }
    None
}

fn decode_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        if bytes.len() >= 24 {
            let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
            let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
            return Some((width, height));
        }
        return None;
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return jpeg_dimensions(bytes);
    }
    webp_dimensions(bytes)
}

fn rgb_to_argb_words(rgba: &[u8]) -> Vec<u32> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|c| {
            u32::from(c[3]) << 24 | u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2])
        })
        .collect()
}

/// `BitmapFactory.decodeStream(...)`: PNG/JPEG decode fully; WEBP
/// only contributes dimensions (pixels are empty) until a real decoder lands.
pub(crate) fn bitmap_factory_decode_stream(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = require_payload!(vm, args[0] => Native::ByteArrayInputStream { bytes, pos } =>
        bytes[*pos..].to_vec());
    decode_bitmap_bytes(vm, &bytes, JValue::Null)
}

pub(crate) fn bitmap_factory_decode_array(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let offset = int_of(vm, args[1]);
    let length = int_of(vm, args[2]);
    let Some(end) = offset
        .checked_add(length)
        .filter(|_| offset >= 0 && length >= 0)
    else {
        return Err(aioobe(vm, offset, bytes.len() as i32));
    };
    let slice = bytes
        .get(offset as usize..end as usize)
        .ok_or_else(|| aioobe(vm, end, bytes.len() as i32))?;
    decode_bitmap_bytes(vm, slice, args.get(3).copied().unwrap_or(JValue::Null))
}

fn decode_bitmap_bytes(vm: &mut Vm, bytes: &[u8], options: JValue) -> R {
    let dimensions = decode_dimensions(bytes).filter(|&(width, height)| {
        width > 0 && height > 0 && width <= i32::MAX as u32 && height <= i32::MAX as u32
    });
    let mut sample = 1;
    if let JValue::Obj(id) = options {
        let (width, height) = dimensions.map_or((-1, -1), |(w, h)| (w as i32, h as i32));
        vm.instance_field_set(id, "outWidth", JValue::Int(width));
        vm.instance_field_set(id, "outHeight", JValue::Int(height));
        if vm
            .instance_field(id, "inJustDecodeBounds")
            .is_some_and(|value| value.truthy())
        {
            return Ok(JValue::Null);
        }
        let requested = vm
            .instance_field(id, "inSampleSize")
            .map_or(1, |value| int_of(vm, value))
            .max(1) as u32;
        sample = 1 << (u32::BITS - 1 - requested.leading_zeros());
    }
    let Some((width, height)) = dimensions else {
        return Ok(JValue::Null);
    };
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.starts_with(&[0xFF, 0xD8]) {
        let Some(decoded_bytes) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(8))
        else {
            return Err(bitmap_allocation_error(vm));
        };
        vm.check_coroutine_deadlines()?;
        if decoded_bytes > 16 * 1024 * 1024 || vm.execution.check_allocation(decoded_bytes).is_err()
        {
            return Err(bitmap_allocation_error(vm));
        }
        return match decode_image_rgba(bytes) {
            Ok((width, height, rgba)) => {
                let sampled_width = (width / sample).max(1);
                let sampled_height = (height / sample).max(1);
                let pixels = if sample == 1 {
                    rgb_to_argb_words(&rgba)
                } else {
                    let mut pixels = Vec::with_capacity((sampled_width * sampled_height) as usize);
                    for y in 0..sampled_height {
                        for x in 0..sampled_width {
                            let offset = ((y * width + x) * sample * 4) as usize;
                            let Some(&[r, g, b, a]) = rgba.get(offset..offset + 4) else {
                                return Ok(JValue::Null);
                            };
                            pixels.push(u32::from_be_bytes([a, r, g, b]));
                        }
                    }
                    pixels
                };
                bitmap_alloc(vm, sampled_width as i32, sampled_height as i32, pixels)
            }
            Err(e) => {
                log::warn!("BitmapFactory: decode failed: {e}");
                Ok(JValue::Null)
            }
        };
    }
    log::warn!("BitmapFactory: non-PNG/JPEG decode is dimension-only ({width}x{height})");
    bitmap_alloc(
        vm,
        (width / sample).max(1) as i32,
        (height / sample).max(1) as i32,
        Vec::new(),
    )
}
fn canvas_bitmap_id(vm: &mut Vm, v: JValue) -> Result<u32, NatErr> {
    require_payload!(vm, v => Native::Canvas { bitmap, .. });
    Ok(*bitmap)
}

pub(crate) fn canvas_init(vm: &mut Vm, args: &[JValue]) -> R {
    let bitmap = match args[1] {
        JValue::Obj(id) => id,
        _ => return Err(npe(vm)),
    };
    initialize_receiver!(
        vm,
        args,
        Native::Canvas {
            bitmap,
            transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            stack: Vec::new(),
        }
    )
}

pub(crate) fn canvas_save(_vm: &mut Vm, _args: &[JValue]) -> R {
    let vm = _vm;
    require_payload!(mut vm, _args[0] => Native::Canvas { transform, stack, .. });
    if stack.len() >= 1024 {
        return Err(iae(vm, "canvas save stack exhausted"));
    }
    stack.push(*transform);
    Ok(JValue::Int(stack.len() as i32))
}

pub(crate) fn canvas_restore(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Canvas { transform, stack, .. });
    if let Some(saved) = stack.pop() {
        *transform = saved;
    }
    Ok(JValue::Null)
}

pub(crate) fn canvas_translate(vm: &mut Vm, args: &[JValue]) -> R {
    let dx = float_of(vm, args[1]);
    let dy = float_of(vm, args[2]);
    require_payload!(mut vm, args[0] => Native::Canvas { transform, .. });
    transform[4] += transform[0] * dx + transform[2] * dy;
    transform[5] += transform[1] * dx + transform[3] * dy;
    Ok(JValue::Null)
}

pub(crate) fn canvas_rotate(vm: &mut Vm, args: &[JValue]) -> R {
    let radians = float_of(vm, args[1]).to_radians();
    let (sin, cos) = radians.sin_cos();
    require_payload!(mut vm, args[0] => Native::Canvas { transform, .. });
    let [a, b, c, d, tx, ty] = *transform;
    *transform = [
        a * cos + c * sin,
        b * cos + d * sin,
        c * cos - a * sin,
        d * cos - b * sin,
        tx,
        ty,
    ];
    Ok(JValue::Null)
}

pub(crate) fn paint_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.instance_field_set(id, "flags", args.get(1).copied().unwrap_or(JValue::Int(0)));
    vm.arena.objects[id as usize].native = Some(Native::Paint {
        color: 0xff00_0000u32 as i32,
        text_size: 16.0,
        stroke_width: 0.0,
        style: 0,
    });
    Ok(JValue::Null)
}

pub(crate) fn paint_set_color(vm: &mut Vm, args: &[JValue]) -> R {
    let color = int_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::Paint { color: slot, .. });
    *slot = color;
    Ok(JValue::Null)
}

pub(crate) fn paint_set_text_size(vm: &mut Vm, args: &[JValue]) -> R {
    let size = float_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::Paint { text_size: slot, .. });
    *slot = size;
    Ok(JValue::Null)
}

pub(crate) fn paint_set_stroke_width(vm: &mut Vm, args: &[JValue]) -> R {
    let width = float_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::Paint { stroke_width: slot, .. });
    *slot = width;
    Ok(JValue::Null)
}

pub(crate) fn paint_set_style(vm: &mut Vm, args: &[JValue]) -> R {
    let style = require_payload!(vm, args[1] => Native::Enum { ordinal, .. } => *ordinal);
    require_payload!(mut vm, args[0] => Native::Paint { style: slot, .. });
    *slot = style;
    Ok(JValue::Null)
}

pub(crate) fn paint_get_style(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match payload(vm, args[0]) {
        Some(Native::Paint { style: 0, .. }) => "FILL",
        Some(Native::Paint { style: 1, .. }) => "STROKE",
        Some(Native::Paint { style: 2, .. }) => "FILL_AND_STROKE",
        _ => return Err(npe(vm)),
    };
    let ty = vm.intern("Landroid/graphics/Paint$Style;");
    let name = vm.intern(name);
    vm.static_field_get(crate::vm::FieldRef {
        name,
        ty,
        class_desc: ty,
    })
    .map_err(nat_fatal)
}

pub(crate) fn rect_init(vm: &mut Vm, args: &[JValue]) -> R {
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::Rect {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    });
    Ok(JValue::Null)
}

pub(crate) fn rect_init_4(vm: &mut Vm, args: &[JValue]) -> R {
    rect_init(vm, args)?;
    let (l, t, r, b) = (
        int_of(vm, args[1]),
        int_of(vm, args[2]),
        int_of(vm, args[3]),
        int_of(vm, args[4]),
    );
    require_payload!(mut vm, args[0] => Native::Rect { left, top, right, bottom });
    *left = l;
    *top = t;
    *right = r;
    *bottom = b;
    Ok(JValue::Null)
}

pub(crate) fn rect_set(vm: &mut Vm, args: &[JValue]) -> R {
    rect_init_4(vm, args)
}

pub(crate) const GRAPHICS_TABLE: &[NativeEntry] = binding_table! {
    ["Landroid/graphics/Bitmap;"]
        instance "getWidth" "()I" => getter!(Bitmap { width, .. } => JValue::Int(*width));
        instance "getHeight" "()I" => getter!(Bitmap { height, .. } => JValue::Int(*height));
        instance "getPixel" "(II)I" => bitmap_get_pixel;
        instance "getPixels" "([IIIIIII)V" => transfer_pixels::<false>;
        instance "setPixels" "([IIIIIII)V" => transfer_pixels::<true>;
        instance "recycle" "()V" => return_void;
        instance "eraseColor" "(I)V" => bitmap_erase_color;
        instance "copy" "(Landroid/graphics/Bitmap$Config;Z)Landroid/graphics/Bitmap;" => |vm, args| {
            let (width, height, pixels) = bitmap_parts(vm, args[0])?;
            bitmap_alloc(vm, width, height, pixels)
        };
        static "createBitmap" "(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;" => bitmap_create_empty;
        static "createBitmap" "(Landroid/graphics/Bitmap;IIII)Landroid/graphics/Bitmap;" => bitmap_crop;
        instance "compress" "(Landroid/graphics/Bitmap$CompressFormat;ILjava/io/OutputStream;)Z" => bitmap_compress;
    ["Landroid/graphics/BitmapFactory;"]
        static "decodeStream" "(Ljava/io/InputStream;)Landroid/graphics/Bitmap;" => bitmap_factory_decode_stream;
        static "decodeByteArray" "([BII)Landroid/graphics/Bitmap;" => bitmap_factory_decode_array;
        static "decodeByteArray" "([BIILandroid/graphics/BitmapFactory$Options;)Landroid/graphics/Bitmap;" => bitmap_factory_decode_array;
    ["Landroid/graphics/BitmapFactory$Options;"] instance "<init>" "()V" => return_void;
    ["Landroid/graphics/Canvas;"]
        instance "<init>" "(Landroid/graphics/Bitmap;)V" => canvas_init;
        instance "drawBitmap" "(Landroid/graphics/Bitmap;Landroid/graphics/Rect;Landroid/graphics/Rect;Landroid/graphics/Paint;)V" => raster::draw_bitmap;
        instance "drawBitmap" "(Landroid/graphics/Bitmap;FFLandroid/graphics/Paint;)V" => raster::draw_xy;
        instance "drawColor" "(I)V" => raster::draw_color;
        instance "save" "()I" => canvas_save;
        instance "restore" "()V" => canvas_restore;
        instance "translate" "(FF)V" => canvas_translate;
        instance "rotate" "(F)V" => canvas_rotate;
    ["Landroid/graphics/Paint;"]
        instance "<init>" ["()V", "(I)V"] => paint_init;
        instance "setStrokeCap" "(Landroid/graphics/Paint$Cap;)V" => |vm,a| raster::set_enum(vm,a,"cap");
        instance "setStrokeJoin" "(Landroid/graphics/Paint$Join;)V" => |vm,a| raster::set_enum(vm,a,"join");
        instance "setColor" "(I)V" => paint_set_color;
        instance "setTextSize" "(F)V" => paint_set_text_size;
        instance "setStrokeWidth" "(F)V" => paint_set_stroke_width;
        instance "setStyle" "(Landroid/graphics/Paint$Style;)V" => paint_set_style;
        instance "setAntiAlias" "(Z)V" => |vm, args| raster::set_flag(vm,args,1);
        instance "setTypeface" "(Landroid/graphics/Typeface;)Landroid/graphics/Typeface;" => |vm, args| {
            vm.instance_field_set(args[0].as_obj(), "typeface", args[1]);
            Ok(args[1])
        };
        instance "getColor" "()I" => getter!(Paint { color, .. } => JValue::Int(*color));
        instance "getStyle" "()Landroid/graphics/Paint$Style;" => paint_get_style;
        instance "getTextSize" "()F" => getter!(Paint { text_size, .. } => JValue::Float(*text_size));
    ["Landroid/graphics/Rect;"]
        instance "<init>" "()V" => rect_init;
        instance "<init>" "(IIII)V" => rect_init_4;
        instance "set" "(IIII)V" => rect_set;
        instance "width" "()I" => getter!(Rect { left, right, .. } => JValue::Int(*right - *left));
        instance "height" "()I" => getter!(Rect { top, bottom, .. } => JValue::Int(*bottom - *top));
    ["Landroid/graphics/ImageDecoder;"]
        static "decodeBitmap" "(Landroid/graphics/ImageDecoder$Source;Landroid/graphics/ImageDecoder$OnHeaderDecodedListener;)Landroid/graphics/Bitmap;" =>
            |vm, _args| bitmap_alloc(vm, 0, 0, Vec::new());
    ["Landroid/graphics/pdf/PdfRenderer$Page;"]
        instance "<init>" "()V" => canvas_rotate;
        instance "render" "(Landroid/graphics/Bitmap;Landroid/graphics/Rect;Landroid/graphics/Matrix;I)V" => return_void;
    ["Landroid/text/TextPaint;"] instance "<init>" "()V" => paint_init;
    ["Landroid/text/StaticLayout;"]
        instance "<init>" "(Landroid/text/CharSequence;Landroid/text/TextPaint;ILandroid/text/Layout$Alignment;FFZ)V" => return_void;
    ["Landroid/text/StaticLayout$Builder;"]
        static "obtain" "(Landroid/text/CharSequence;IILandroid/text/TextPaint;I)Landroid/text/StaticLayout$Builder;" =>
            |vm, _args| opaque_object(vm, "Landroid/text/StaticLayout$Builder;");
        instance "build" "()Landroid/text/StaticLayout;" => |vm, _| opaque_object(vm, "Landroid/text/StaticLayout;");
    ["Landroid/text/Layout;"] instance "draw" "(Landroid/graphics/Canvas;)V" => return_void;
};

#[test]
fn pixel_transfer_respects_stride_and_does_not_allocate_guest_objects() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let bitmap = bitmap_alloc(&mut vm, 2, 2, vec![0; 4]).unwrap();
    let array = alloc_arr(&mut vm, "I", 5, || ArrayData::Int(vec![0, -1, 0, 7, 0])).unwrap();
    let paint = opaque_object(&mut vm, "Landroid/graphics/Paint;").unwrap();
    paint_init(&mut vm, &[paint]).unwrap();
    let before = vm.arena.live_count();
    paint_set_color(&mut vm, &[paint, JValue::Int(7)]).unwrap();
    let mut args = [
        bitmap,
        array,
        JValue::Int(1),
        JValue::Int(2),
        JValue::Int(1),
        JValue::Int(0),
        JValue::Int(1),
        JValue::Int(2),
    ];
    transfer_pixels::<true>(&mut vm, &args).unwrap();
    args[2] = JValue::Int(0);
    transfer_pixels::<false>(&mut vm, &args).unwrap();
    assert!(
        matches!(payload(&vm, array), Some(Native::Array(ArrayData::Int(v))) if v == &[-1, -1, 7, 7, 0])
    );
    assert_eq!(before, vm.arena.live_count());
    args[2] = JValue::Int(i32::MAX);
    assert!(transfer_pixels::<true>(&mut vm, &args).is_err());
    assert!(paint_set_color(&mut vm, &[JValue::Null, JValue::Int(7)]).is_err());
}
