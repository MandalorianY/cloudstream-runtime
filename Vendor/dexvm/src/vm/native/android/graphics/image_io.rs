//! Android Bitmap compression, encoded dimensions, and bounded image decoding.

use super::*;
use crate::vm::native::output_stream_append;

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
pub(super) fn decode_image_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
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
