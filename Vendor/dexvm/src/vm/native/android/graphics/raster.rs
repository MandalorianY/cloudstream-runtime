//! A bounded, headless canvas. Rasterize coverage in small tiles; guest bitmaps
//! stay straight-alpha ARGB and are never duplicated for ordinary draws.
use super::*;
use crate::vm::object::GraphicsShader;
use raqote::{
    AntialiasMode, DrawOptions, DrawTarget, LineCap, LineJoin, PathBuilder, Point, SolidSource,
    Source, StrokeStyle, Transform,
};
#[cfg(vm_graphics)]
#[path = "../../../platform/apple/raster.rs"]
pub(crate) mod apple;
mod clip;
mod measure;
mod rounded;
mod shader;
use shader::*;

const CANVAS: &str = "Landroid/graphics/Canvas;";
const PAINT: &str = "Landroid/graphics/Paint;";
const RECT: &str = "Landroid/graphics/RectF;";
const PATH: &str = "Landroid/graphics/Path;";
const MATRIX: &str = "Landroid/graphics/Matrix;";
const SHADER: &str = "Landroid/graphics/Shader;";

fn field(vm: &Vm, v: JValue, key: &str) -> JValue {
    if let JValue::Obj(id) = v {
        vm.instance_field(id, key).unwrap_or(JValue::Null)
    } else {
        JValue::Null
    }
}
fn set(vm: &mut Vm, v: JValue, key: &str, value: JValue) -> R {
    if !vm.instance_field_set(v.as_obj(), key, value) {
        return Err(npe(vm));
    }
    Ok(JValue::Null)
}
fn ordinal(vm: &mut Vm, v: JValue) -> Result<i32, NatErr> {
    require_payload!(vm, v => Native::Enum { ordinal, .. });
    Ok(*ordinal)
}
pub(super) fn set_enum(vm: &mut Vm, a: &[JValue], key: &str) -> R {
    let value = ordinal(vm, a[1])?;
    set(vm, a[0], key, JValue::Int(value))
}
pub(super) fn set_flag(vm: &mut Vm, a: &[JValue], bit: i32) -> R {
    let flags = field(vm, a[0], "flags").as_int();
    set(
        vm,
        a[0],
        "flags",
        JValue::Int(if a[1].as_int() != 0 {
            flags | bit
        } else {
            flags & !bit
        }),
    )
}
fn alpha(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(mut vm, a[0] => Native::Paint { color, .. });
    *color = (*color & 0xffffff) | (a[1].as_int().clamp(0, 255) << 24);
    Ok(JValue::Null)
}
pub(super) const SIDES: [&str; 4] = ["left", "top", "right", "bottom"];
fn bounds(vm: &Vm, v: JValue) -> [f32; 4] {
    SIDES.map(|name| float_of(vm, field(vm, v, name)))
}
fn rect(vm: &mut Vm, a: &[JValue]) -> R {
    let b = match a.len() {
        1 => [0.; 4],
        2 if a[1].is_null_ref() => return Err(npe(vm)),
        2 => bounds(vm, a[1]),
        3 => {
            let [l, t, r, b] = bounds(vm, a[0]);
            let x = float_of(vm, a[1]);
            let y = float_of(vm, a[2]);
            [l + x, t + y, r - x, b - y]
        }
        _ => [1, 2, 3, 4].map(|i| float_of(vm, a[i])),
    };
    for (key, n) in SIDES.into_iter().zip(b) {
        set(vm, a[0], key, JValue::Float(n))?;
    }
    Ok(JValue::Null)
}
fn scale(vm: &mut Vm, a: &[JValue]) -> R {
    let (x, y) = (float_of(vm, a[1]), float_of(vm, a[2]));
    require_payload!(mut vm, a[0] => Native::Canvas { transform: t, .. });
    t[0] *= x;
    t[1] *= x;
    t[2] *= y;
    t[3] *= y;
    Ok(JValue::Null)
}
fn command(vm: &mut Vm, a: &[JValue], op: u8) -> R {
    let mut row = [0.; 7];
    row[0] = op as f32;
    for (i, v) in a.iter().enumerate().skip(1) {
        row[i] = float_of(vm, *v);
    }
    require_payload!(mut vm, a[0] => Native::GraphicsPath(items));
    if items.len() >= 4096 || !valid_command(&row) {
        return Err(iae(vm, "invalid or excessive path"));
    }
    items.push(row);
    vm.arena.update_payload_size(a[0].as_obj());
    Ok(JValue::Null)
}
fn transform_path(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    let [sx, sy, dx, dy] = matrix(vm, a[1]);
    let mapped = |mut row: [f32; 7]| {
        let points = match row[0] as u8 {
            0 | 1 => 1,
            2 => 2,
            4 => 3,
            _ => 0,
        };
        for point in row[1..].chunks_exact_mut(2).take(points) {
            point[0] = sx * point[0] + dx;
            point[1] = sy * point[1] + dy;
        }
        row
    };
    require_payload!(vm, a[0] => Native::GraphicsPath(items));
    // Check the entire bounded path first: invalid coordinates must not
    // leave a partially transformed path or escape the draw budget.
    if items.iter().any(|row| !valid_command(&mapped(*row))) {
        return Err(iae(vm, "invalid transformed path"));
    }
    let dest = a
        .get(2)
        .copied()
        .filter(|v| !v.is_null_ref())
        .unwrap_or(a[0]);
    if dest != a[0] {
        let copy = items.iter().copied().map(mapped).collect();
        require_payload!(mut vm, dest => Native::GraphicsPath(target));
        *target = copy;
        vm.arena.update_payload_size(dest.as_obj());
    } else {
        require_payload!(mut vm, dest => Native::GraphicsPath(target));
        for row in target {
            *row = mapped(*row);
        }
    }
    Ok(JValue::Null)
}

fn valid_command(row: &[f32; 7]) -> bool {
    row.iter().all(|v| v.is_finite() && v.abs() <= 1e6)
}

fn path_init(vm: &mut Vm, a: &[JValue]) -> R {
    vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::GraphicsPath(Vec::new()));
    vm.arena.update_payload_size(a[0].as_obj());
    Ok(JValue::Null)
}
fn emit(p: &mut PathBuilder, items: &[[f32; 7]]) {
    for &[op, x, y, u, v, tx, ty] in items {
        match op as u8 {
            0 => p.move_to(x, y),
            1 => p.line_to(x, y),
            2 => p.quad_to(x, y, u, v),
            4 => p.cubic_to(x, y, u, v, tx, ty),
            _ => p.close(),
        }
    }
}

fn round_rect(p: &mut PathBuilder, rect: [f32; 4], x: f32, y: f32) {
    emit(p, &rounded::commands(rect, [x, y, x, y, x, y, x, y], false));
}
enum Shape {
    Line,
    Circle,
    Rect,
    Round,
    Path,
}
fn draw(vm: &mut Vm, a: &[JValue], kind: Shape) -> R {
    let mut p = PathBuilder::new();
    let n = |i| float_of(vm, a[i]);
    let line = matches!(kind, Shape::Line);
    match kind {
        Shape::Line => {
            p.move_to(n(1), n(2));
            p.line_to(n(3), n(4));
        }
        Shape::Circle => {
            let (x, y, r) = (n(1), n(2), n(3));
            if r <= 0. {
                return Ok(JValue::Null);
            }
            round_rect(&mut p, [x - r, y - r, x + r, y + r], r, r);
        }
        Shape::Rect => {
            let [l, t, r, b] = if a.len() == 3 {
                if a[1].is_null_ref() {
                    return Err(npe(vm));
                }
                bounds(vm, a[1])
            } else {
                [n(1), n(2), n(3), n(4)]
            };
            if r <= l || b <= t {
                return Ok(JValue::Null);
            }
            p.rect(l, t, r - l, b - t);
        }
        Shape::Round => {
            let b = bounds(vm, a[1]);
            if b[2] <= b[0] || b[3] <= b[1] {
                return Ok(JValue::Null);
            }
            round_rect(&mut p, b, n(2), n(3));
        }
        Shape::Path => {
            require_payload!(vm, a[1] => Native::GraphicsPath(items));
            emit(&mut p, items);
        }
    }
    let paint = a[a.len() - 1];
    require_payload!(vm, paint => Native::Paint { style, stroke_width, color, .. });
    let style = if line { 1 } else { *style };
    let width = *stroke_width;
    let brush = Brush::paint(vm, a[0], paint, *color as u32)?;
    render(
        vm,
        a[0],
        Coverage::Path(p.finish()),
        paint,
        style,
        width,
        brush,
    )
}

enum Coverage {
    Path(raqote::Path),
    #[cfg(vm_graphics)]
    Text(apple::Line),
}
// Conservative device-space bounds avoid repainting every tile for each
// small shape. Reject non-finite/outsize geometry before curve flattening.
fn extent(path: &raqote::Path, tx: Transform, pad: f32) -> Option<[i32; 4]> {
    use raqote::PathOp::*;
    let mut lo = Point::new(f32::INFINITY, f32::INFINITY);
    let mut hi = Point::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut include = |p: Point| {
        let p = tx.transform_point(p);
        if !p.x.is_finite() || !p.y.is_finite() || p.x.abs() > 1e6 || p.y.abs() > 1e6 {
            return None;
        }
        lo = lo.min(p);
        hi = hi.max(p);
        Some(())
    };
    for op in &path.ops {
        match *op {
            MoveTo(p) | LineTo(p) => include(p)?,
            QuadTo(c, p) => {
                include(c)?;
                include(p)?;
            }
            CubicTo(c, d, p) => {
                include(c)?;
                include(d)?;
                include(p)?;
            }
            Close => {}
        }
    }
    Some([
        (lo.x - pad).floor() as i32,
        (lo.y - pad).floor() as i32,
        (hi.x + pad).ceil() as i32,
        (hi.y + pad).ceil() as i32,
    ])
}
fn render(
    vm: &mut Vm,
    canvas: JValue,
    coverage: Coverage,
    paint: JValue,
    style: i32,
    width: f32,
    brush: Brush,
) -> R {
    require_payload!(vm, canvas => Native::Canvas { bitmap, transform, clip, .. });
    let clip = *clip;
    let dest = JValue::Obj(*bitmap);
    let [a, b, c, d, e, f] = *transform;
    let tx = Transform::new(a, b, c, d, e, f);
    let Some(inv) = tx.inverse() else {
        return Ok(JValue::Null);
    };
    if !tx.to_array().iter().all(|n| n.is_finite())
        || !inv.to_array().iter().all(|n| n.is_finite())
        || !width.is_finite()
    {
        return Ok(JValue::Null);
    }
    require_payload!(vm, dest => Native::Bitmap { width: w, height: h, pixels });
    let (w, h) = (*w, *h);
    if w <= 0 || h <= 0 || w as usize * h as usize != pixels.len() {
        return Err(iae(vm, "invalid destination bitmap"));
    }
    let flags = field(vm, paint, "flags").as_int();
    let opts = DrawOptions {
        antialias: if flags & 1 != 0 {
            AntialiasMode::Gray
        } else {
            AntialiasMode::None
        },
        ..Default::default()
    };
    let stroke = StrokeStyle {
        width: if width > 0. {
            width
        } else {
            1. / a.hypot(b).max(c.hypot(d)).max(1e-6)
        },
        cap: match field(vm, paint, "cap").as_int() {
            1 => LineCap::Round,
            2 => LineCap::Square,
            _ => LineCap::Butt,
        },
        join: match field(vm, paint, "join").as_int() {
            1 => LineJoin::Round,
            2 => LineJoin::Bevel,
            _ => LineJoin::Miter,
        },
        ..Default::default()
    };
    let white = Source::Solid(SolidSource {
        a: 255,
        r: 255,
        g: 255,
        b: 255,
    });
    let pad = if style == 0 {
        1.
    } else {
        1. + 4. * stroke.width * (a.hypot(b) + c.hypot(d))
    };
    if !pad.is_finite() || pad > 1e6 {
        return Err(iae(vm, "stroke exceeds raster limits"));
    }
    let [x0, y0, x1, y1] = match &coverage {
        Coverage::Path(path) => {
            extent(path, tx, pad).ok_or_else(|| iae(vm, "invalid canvas coordinates"))?
        }
        #[cfg(vm_graphics)]
        Coverage::Text(line) => line.extent(tx, pad),
    };
    let (right, bottom) = (w.min(x1), h.min(y1));
    if right <= x0.max(0) || bottom <= y0.max(0) {
        return Ok(JValue::Null);
    }
    let mut tile = vec![0u32; 128 * 128];
    for top in (y0.max(0)..bottom).step_by(128) {
        for left in (x0.max(0)..right).step_by(128) {
            vm.check_coroutine_deadlines()?;
            let (tw, th) = ((right - left).min(128), (bottom - top).min(128));
            let data = &mut tile[..(tw * th) as usize];
            data.fill(0);
            let transform = tx.then_translate(raqote::Vector::new(-(left as f32), -(top as f32)));
            match &coverage {
                #[cfg(vm_graphics)]
                Coverage::Text(line) => {
                    if !line.draw(data, tw, th, transform, style, width, flags & 1 != 0) {
                        return Err(iae(vm, "text rasterization failed"));
                    }
                }
                Coverage::Path(path) => {
                    let mut target = DrawTarget::from_backing(tw, th, &mut *data);
                    target.set_transform(&transform);
                    if style != 1 {
                        target.fill(path, &white, &opts);
                    }
                    if style != 0 {
                        target.stroke(path, &white, &stroke, &opts);
                    }
                }
            }
            let mask = clip::mask(vm, clip);
            for (i, pixel) in data.iter_mut().enumerate() {
                if *pixel == 0 {
                    continue;
                }
                let x = left + i as i32 % tw;
                let y = top + i as i32 / tw;
                if !clip::contains(mask, y as usize * w as usize + x as usize) {
                    *pixel = 0;
                    continue;
                }
                let point = inv.transform_point(Point::new(x as f32 + 0.5, y as f32 + 0.5));
                *pixel = opacity(brush.sample(vm, point, flags & 2 != 0), *pixel >> 24);
            }
            require_payload!(mut vm, dest => Native::Bitmap { pixels, .. });
            for (row, src) in data.chunks_exact(tw as usize).enumerate() {
                let offset = (top as usize + row) * w as usize + left as usize;
                for (dst, s) in pixels[offset..].iter_mut().zip(src) {
                    *dst = over(*s, *dst);
                }
            }
        }
    }
    Ok(JValue::Null)
}
pub(super) fn draw_color(vm: &mut Vm, a: &[JValue]) -> R {
    let dest = canvas_bitmap_id(vm, a[0])?;
    let color = a[1].as_int() as u32;
    let clip = require_payload!(vm,a[0] => Native::Canvas { clip,.. } => *clip);
    let (Some(Native::Bitmap { pixels, .. }), mask) = payload_mut_two(
        vm,
        JValue::Obj(dest),
        clip.map_or(JValue::Null, JValue::Obj),
    ) else {
        return Err(npe(vm));
    };
    let mask = match mask {
        Some(Native::Array(ArrayData::Int(words))) => Some(words.as_slice()),
        _ => None,
    };
    for (i, pixel) in pixels.iter_mut().enumerate() {
        if clip::contains(mask, i) {
            *pixel = over(color, *pixel);
        }
    }
    Ok(JValue::Null)
}
fn dimensions(vm: &mut Vm, v: JValue) -> Result<[f32; 4], NatErr> {
    require_payload!(vm, v => Native::Bitmap { width, height, .. });
    Ok([0., 0., *width as f32, *height as f32])
}
pub(super) fn draw_xy(vm: &mut Vm, a: &[JValue]) -> R {
    let src = dimensions(vm, a[1])?;
    let (x, y) = (float_of(vm, a[2]), float_of(vm, a[3]));
    image(vm, a, src, [x, y, x + src[2], y + src[3]])
}
pub(super) fn draw_bitmap(vm: &mut Vm, a: &[JValue]) -> R {
    let src = if a[2].is_null_ref() {
        dimensions(vm, a[1])?
    } else {
        bounds(vm, a[2])
    };
    let dst = if a[3].is_null_ref() {
        let id = canvas_bitmap_id(vm, a[0])?;
        dimensions(vm, JValue::Obj(id))?
    } else {
        bounds(vm, a[3])
    };
    image(vm, a, src, dst)
}
pub(in super::super) fn page_image(
    vm: &mut Vm,
    canvas: JValue,
    size: [i32; 2],
    view: [i32; 2],
    pixels: Vec<u32>,
) -> R {
    let bitmap = bitmap_alloc(vm, size[0], size[1], pixels)?;
    vm.retain_native_values(&[bitmap]);
    let src = dimensions(vm, bitmap)?;
    image(
        vm,
        &[canvas, bitmap, JValue::Null, JValue::Null, JValue::Null],
        src,
        [0., 0., view[0] as f32, view[1] as f32],
    )
}

fn image(vm: &mut Vm, a: &[JValue], src: [f32; 4], dst: [f32; 4]) -> R {
    let full = dimensions(vm, a[1])?;
    let [l, t, r, b] = dst;
    if l >= r || t >= b || src[0] >= src[2] || src[1] >= src[3] {
        return Ok(JValue::Null);
    }
    let sx = (r - l) / (src[2] - src[0]);
    let sy = (b - t) / (src[3] - src[1]);
    let matrix = [sx, sy, l - src[0] * sx, t - src[1] * sy];
    let clipped = [
        src[0].max(0.),
        src[1].max(0.),
        src[2].min(full[2]),
        src[3].min(full[3]),
    ];
    let [x, y, u, v] = clipped;
    if x >= u || y >= v {
        return Ok(JValue::Null);
    }
    let mut p = PathBuilder::new();
    p.rect(
        x * sx + matrix[2],
        y * sy + matrix[3],
        (u - x) * sx,
        (v - y) * sy,
    );
    let alpha = match payload(vm, a[4]) {
        Some(Native::Paint { color, .. }) => (*color as u32) >> 24,
        _ => 255,
    };
    let brush = Brush::image(vm, a[0], a[1], matrix, clipped.map(|n| n as i32), alpha)?;
    render(vm, a[0], Coverage::Path(p.finish()), a[4], 0, 0., brush)
}
fn scaled_bitmap(vm: &mut Vm, a: &[JValue]) -> R {
    let src = dimensions(vm, a[0])?;
    let (w, h) = (a[1].as_int(), a[2].as_int());
    if w <= 0 || h <= 0 || src[2] <= 0. || src[3] <= 0. {
        return Err(iae(vm, "invalid bitmap dimensions"));
    }
    let out = bitmap_create_empty(vm, &[a[1], a[2], JValue::Null])?;
    let canvas = alloc(vm, CANVAS, Native::Opaque)?;
    canvas_init(vm, &[canvas, out])?;
    let paint = alloc(vm, PAINT, Native::Opaque)?;
    paint_init(vm, &[paint])?;
    set_flag(vm, &[paint, a[3]], 2)?;
    image(
        vm,
        &[canvas, a[0], JValue::Null, JValue::Null, paint],
        src,
        [0., 0., w as f32, h as f32],
    )?;
    Ok(out)
}
// View effects describe composition by the host; they do not mutate backing bitmaps.
fn blur_effect(vm: &mut Vm, a: &[JValue]) -> R {
    let (x, y) = (float_of(vm, a[0]), float_of(vm, a[1]));
    if !x.is_finite() || !y.is_finite() || x < 0. || y < 0. {
        return Err(iae(vm, "invalid blur radius"));
    }
    ordinal(vm, a[2])?;
    let effect = alloc(vm, "Landroid/graphics/RenderEffect;", Native::Opaque)?;
    set(vm, effect, "radiusX", JValue::Float(x))?;
    set(vm, effect, "radiusY", JValue::Float(y))?;
    set(vm, effect, "edgeTreatment", a[2])?;
    Ok(effect)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Landroid/graphics/RenderEffect;"]
        static "createBlurEffect" "(FFLandroid/graphics/Shader$TileMode;)Landroid/graphics/RenderEffect;" => rooted_native!(blur_effect);
    ["Landroid/graphics/Bitmap;"]
        static "createScaledBitmap" "(Landroid/graphics/Bitmap;IIZ)Landroid/graphics/Bitmap;" => rooted_native!(scaled_bitmap);
    [PAINT]
        instance "setTextAlign" "(Landroid/graphics/Paint$Align;)V" => |vm,a|set_enum(vm,a,"align");
        instance "setLetterSpacing" "(F)V" => |vm,a|set(vm,a[0],"spacing",a[1]);
        instance "getLetterSpacing" "()F" => |vm,a|Ok(field(vm,a[0],"spacing"));
    [RECT]
        instance "<init>" ["()V", "(FFFF)V", "(Landroid/graphics/RectF;)V","(Landroid/graphics/Rect;)V"] => rect;
        instance "inset" "(FF)V" => rect;
        instance "set" ["(FFFF)V","(Landroid/graphics/Rect;)V","(Landroid/graphics/RectF;)V"] => rect;
        instance "width" "()F" => |vm,a|{let [l,_,r,_]=bounds(vm,a[0]);Ok(JValue::Float(r-l))};
        instance "height" "()F" => |vm,a|{let [_,t,_,b]=bounds(vm,a[0]);Ok(JValue::Float(b-t))};
        instance "isEmpty" "()Z" => |vm,a|{let [l,t,r,b]=bounds(vm,a[0]);Ok(JValue::Int(i32::from(l>=r || t>=b)))};
    ["Landroid/graphics/Rect;"] instance "exactCenterY" "()F" => |vm,a|{let b=bounds(vm,a[0]);Ok(JValue::Float((b[1]+b[3])*0.5))};
    ["Landroid/graphics/Bitmap;"]
        instance "getByteCount" "()I" => |vm,a|match payload(vm,a[0]){Some(Native::Bitmap{pixels,..})=>Ok(JValue::Int((pixels.len()*4)as i32)),_=>Err(npe(vm))};
    [CANVAS]
        instance "scale" "(FF)V" => scale;
        instance "drawBitmap" "(Landroid/graphics/Bitmap;Landroid/graphics/Rect;Landroid/graphics/RectF;Landroid/graphics/Paint;)V" => draw_bitmap;
        instance "drawLine" "(FFFFLandroid/graphics/Paint;)V" => |vm,a|draw(vm,a,Shape::Line);
        instance "clipPath" "(Landroid/graphics/Path;)Z" => rooted_native!(clip::intersect);
        instance "drawRect" ["(FFFFLandroid/graphics/Paint;)V", "(Landroid/graphics/RectF;Landroid/graphics/Paint;)V", "(Landroid/graphics/Rect;Landroid/graphics/Paint;)V"] => |vm,a|draw(vm,a,Shape::Rect);
        instance "drawCircle" "(FFFLandroid/graphics/Paint;)V" => |vm,a|draw(vm,a,Shape::Circle);
        instance "drawRoundRect" "(Landroid/graphics/RectF;FFLandroid/graphics/Paint;)V" => |vm,a|draw(vm,a,Shape::Round);
        instance "drawPath" "(Landroid/graphics/Path;Landroid/graphics/Paint;)V" => |vm,a|draw(vm,a,Shape::Path);
    ["Landroid/graphics/PointF;"]
        instance "<init>" "()V" => return_void;
        instance "<init>" "(FF)V" => measure::point;
        instance "set" "(FF)V" => measure::point;
    ["Landroid/graphics/PathMeasure;"]
        instance "<init>" "()V" => return_void;
        instance "<init>" "(Landroid/graphics/Path;Z)V" => measure::bind;
        instance "setPath" "(Landroid/graphics/Path;Z)V" => measure::bind;
        instance "getLength" "()F" => measure::length;
        instance "getPosTan" "(F[F[F)Z" => measure::position;
    [PATH]
        instance "<init>" "()V" => path_init;
        instance "reset" "()V" => path_init;
        instance "transform" ["(Landroid/graphics/Matrix;)V", "(Landroid/graphics/Matrix;Landroid/graphics/Path;)V"] => transform_path;
        instance "addRoundRect" ["(Landroid/graphics/RectF;FFLandroid/graphics/Path$Direction;)V", "(FFFF[FLandroid/graphics/Path$Direction;)V"] => rounded::append;
        instance "cubicTo" "(FFFFFF)V" => |vm,a|command(vm,a,4);
        instance "moveTo" "(FF)V" => |vm,a|command(vm,a,0);
        instance "lineTo" "(FF)V" => |vm,a|command(vm,a,1);
        instance "quadTo" "(FFFF)V" => |vm,a|command(vm,a,2);
        instance "close" "()V" => |vm,a|command(vm,a,3);
    [MATRIX]
        instance "<init>" "()V" => set_matrix;
        instance "setScale" "(FF)V" => set_matrix;
        instance "postTranslate" "(FF)Z" => translate;
    [SHADER] instance "setLocalMatrix" "(Landroid/graphics/Matrix;)V" => set_matrix;
    ["Landroid/graphics/BitmapShader;"]
        instance "<init>" "(Landroid/graphics/Bitmap;Landroid/graphics/Shader$TileMode;Landroid/graphics/Shader$TileMode;)V" => bitmap_shader;
    ["Landroid/graphics/RadialGradient;"]
        instance "<init>" "(FFF[I[FLandroid/graphics/Shader$TileMode;)V" => |vm,a|gradient(vm,a,true,true);
        instance "<init>" "(FFFIILandroid/graphics/Shader$TileMode;)V" => |vm,a|gradient(vm,a,true,false);
    ["Landroid/graphics/LinearGradient;"]
        instance "<init>" "(FFFF[I[FLandroid/graphics/Shader$TileMode;)V" => |vm,a|gradient(vm,a,false,true);
        instance "<init>" "(FFFFIILandroid/graphics/Shader$TileMode;)V" => |vm,a|gradient(vm,a,false,false);
    [PAINT]
        instance "setShader" "(Landroid/graphics/Shader;)Landroid/graphics/Shader;" => |vm,a|{set(vm,a[0],"shader",a[1])?;Ok(a[1])};
        instance "getShader" "()Landroid/graphics/Shader;" => |vm,a|Ok(field(vm,a[0],"shader"));
        instance "setColorFilter" "(Landroid/graphics/ColorFilter;)Landroid/graphics/ColorFilter;" => |vm,a|{set(vm,a[0],"colorFilter",a[1])?;Ok(a[1])};
        instance "getColorFilter" "()Landroid/graphics/ColorFilter;" => |vm,a|Ok(field(vm,a[0],"colorFilter"));
        instance "setFilterBitmap" "(Z)V" => |vm,a|set_flag(vm,a,2);
        instance "setAlpha" "(I)V" => alpha;
};

#[cfg(test)]
mod tests;
