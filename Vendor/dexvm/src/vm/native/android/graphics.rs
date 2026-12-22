//! Headless Bitmap, Canvas, Paint, Rect and BitmapFactory compatibility.
//! PNG uses the portable codec; Apple JPEG export uses Image I/O.

use super::*;
pub(crate) mod raster;

mod drawable;
mod image_io;

#[cfg(test)]
use image_io::decode_image_rgba;

pub(crate) use image_io::{
    bitmap_compress, bitmap_factory_decode_array, bitmap_factory_decode_stream,
};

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
            clip: None,
            stack: Vec::new(),
        }
    )
}

pub(crate) fn canvas_save(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Canvas { transform, clip, stack, .. });
    if stack.len() >= 1024 {
        return Err(iae(vm, "canvas save stack exhausted"));
    }
    stack.push((*transform, *clip));
    let depth = stack.len();
    vm.arena.update_payload_size(args[0].as_obj());
    Ok(JValue::Int(depth as i32))
}

pub(crate) fn canvas_restore(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Canvas { transform, clip, stack, .. });
    let count = args.get(1).map_or(stack.len() as i32, |v| v.as_int());
    if count < 1 {
        return Err(if args.len() == 1 {
            guest_exception(
                vm,
                "Ljava/lang/IllegalStateException;",
                "canvas restore underflow",
            )
        } else {
            iae(vm, "invalid canvas save count")
        });
    }
    // A save returns the depth before the push, including the base frame.
    let index = count as usize - 1;
    if let Some(saved) = stack.get(index) {
        (*transform, *clip) = *saved;
        stack.truncate(index);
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

pub(crate) fn rect_set(vm: &mut Vm, args: &[JValue]) -> R {
    if !matches!(args[0], JValue::Obj(_)) || (args.len() == 2 && !matches!(args[1], JValue::Obj(_)))
    {
        return Err(npe(vm));
    }
    for (i, key) in raster::SIDES.iter().enumerate() {
        let value = match args.len() {
            1 => JValue::Int(0),
            2 => vm
                .instance_field(args[1].as_obj(), key)
                .ok_or_else(|| npe(vm))?,
            _ => JValue::Int(int_of(vm, args[i + 1])),
        };
        if !vm.instance_field_set(args[0].as_obj(), key, value) {
            return Err(npe(vm));
        }
    }
    Ok(JValue::Null)
}

fn rect_values(vm: &Vm, rect: JValue) -> [i32; 4] {
    raster::SIDES.map(|name| {
        vm.instance_field(rect.as_obj(), name)
            .unwrap_or(JValue::Int(0))
            .as_int()
    })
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
        instance "restoreToCount" "(I)V" => canvas_restore;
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
        instance "<init>" ["()V", "(IIII)V", "(Landroid/graphics/Rect;)V"] => rect_set;
        instance "set" ["(IIII)V", "(Landroid/graphics/Rect;)V"] => rect_set;
        instance "width" "()I" => |vm,a| {let [l,_,r,_]=rect_values(vm,a[0]);Ok(JValue::Int(r.wrapping_sub(l)))};
        instance "height" "()I" => |vm,a| {let [_,t,_,b]=rect_values(vm,a[0]);Ok(JValue::Int(b.wrapping_sub(t)))};
        instance "isEmpty" "()Z" => |vm,a| {let [l,t,r,b]=rect_values(vm,a[0]);Ok(JValue::Int(i32::from(l>=r || t>=b)))};
    ["Landroid/graphics/drawable/Drawable;"]
        instance "getBounds" "()Landroid/graphics/Rect;" => rooted_native!(drawable::bounds);
        instance "setBounds" ["(IIII)V", "(Landroid/graphics/Rect;)V"] => rooted_native!(drawable::set_bounds);
        // The base callback is empty; setBounds dispatches overrides virtually.
        instance "onBoundsChange" "(Landroid/graphics/Rect;)V" => return_void;
        instance "getConstantState" "()Landroid/graphics/drawable/Drawable$ConstantState;" => |vm,a| super::widget_state::read(vm,a,"constantState");
        instance "mutate" "()Landroid/graphics/drawable/Drawable;" => rooted_native!(drawable::mutate);
    [drawable::BITMAP]
        instance "<init>" ["(Landroid/graphics/Bitmap;)V", "(Landroid/content/res/Resources;Landroid/graphics/Bitmap;)V"] => rooted_native!(drawable::init);
        instance "getBitmap" "()Landroid/graphics/Bitmap;" => |vm,a|super::widget_state::read(vm,a,"bitmap");
    ["Landroid/graphics/drawable/StateListDrawable;"]
        instance "<init>" "()V" => rooted_native!(drawable::init_states);
        instance "addState" "([ILandroid/graphics/drawable/Drawable;)V" => rooted_native!(drawable::add_state);
        instance "setState" "([I)Z" => rooted_native!(drawable::select);
        instance "getCurrent" "()Landroid/graphics/drawable/Drawable;" => |vm,a| super::widget_state::read(vm,a,"selectedDrawable");
        instance "onBoundsChange" "(Landroid/graphics/Rect;)V" => rooted_native!(drawable::state_bounds);
    ["Landroid/graphics/drawable/InsetDrawable;"]
        instance "<init>" "(Landroid/graphics/drawable/Drawable;IIII)V" => rooted_native!(drawable::inset);
        instance "getDrawable" "()Landroid/graphics/drawable/Drawable;" => |vm,a| super::widget_state::read(vm,a,"child");
        instance "onBoundsChange" "(Landroid/graphics/Rect;)V" => rooted_native!(drawable::inset_bounds);
    ["Landroid/graphics/drawable/Drawable$ConstantState;"]
        instance "newDrawable" ["()Landroid/graphics/drawable/Drawable;", "(Landroid/content/res/Resources;)Landroid/graphics/drawable/Drawable;"] => rooted_native!(drawable::new_drawable);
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
