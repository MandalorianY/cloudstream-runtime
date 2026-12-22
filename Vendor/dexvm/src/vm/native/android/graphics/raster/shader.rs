use super::*;

pub(super) fn opacity(color: u32, alpha: u32) -> u32 {
    color & 0xffffff | ((((color >> 24) * alpha + 127) / 255) << 24)
}
pub(super) fn over(src: u32, dst: u32) -> u32 {
    let a = src >> 24;
    if a == 0 {
        return dst;
    }
    if a == 255 || dst >> 24 == 0 {
        return src;
    }
    let s = a * 255;
    let d = (dst >> 24) * (255 - a);
    let sum = s + d;
    let mut out = ((sum + 127) / 255) << 24;
    for shift in [0, 8, 16] {
        out |= ((((src >> shift) & 255) * s + ((dst >> shift) & 255) * d + sum / 2) / sum) << shift;
    }
    out
}
fn mix(left: u32, right: u32, t: f32) -> u32 {
    let t = t.clamp(0., 1.);
    let a = (left >> 24) as f32 * (1. - t);
    let b = (right >> 24) as f32 * t;
    if a + b == 0. {
        return 0;
    }
    let mut out = ((a + b).round() as u32) << 24;
    for shift in [0, 8, 16] {
        let x = ((left >> shift) & 255) as f32;
        let y = ((right >> shift) & 255) as f32;
        out |= (((x * a + y * b) / (a + b)).round() as u32) << shift;
    }
    out
}
fn tile(t: f32, mode: i32) -> Option<f32> {
    match mode {
        1 => Some(t.rem_euclid(1.)),
        2 => Some(1. - (t.rem_euclid(2.) - 1.).abs()),
        3 if !(0.0..=1.0).contains(&t) => None,
        _ => Some(t.clamp(0., 1.)),
    }
}
const KEYS: [&str; 4] = ["sx", "sy", "dx", "dy"];
pub(super) fn matrix(vm: &Vm, v: JValue) -> [f32; 4] {
    if v.is_null_ref() {
        [1., 1., 0., 0.]
    } else {
        KEYS.map(|key| float_of(vm, field(vm, v, key)))
    }
}
pub(super) fn set_matrix(vm: &mut Vm, a: &[JValue]) -> R {
    let m = match a.len() {
        1 => matrix(vm, JValue::Null),
        2 => matrix(vm, a[1]),
        _ => [float_of(vm, a[1]), float_of(vm, a[2]), 0., 0.],
    };
    for (key, n) in KEYS.into_iter().zip(m) {
        set(vm, a[0], key, JValue::Float(n))?;
    }
    Ok(JValue::Null)
}
pub(super) fn translate(vm: &mut Vm, a: &[JValue]) -> R {
    for (key, v) in [("dx", a[1]), ("dy", a[2])] {
        let n = float_of(vm, field(vm, a[0], key)) + float_of(vm, v);
        set(vm, a[0], key, JValue::Float(n))?;
    }
    Ok(JValue::Int(1))
}
fn install(vm: &mut Vm, v: JValue, shader: GraphicsShader) -> R {
    vm.arena.objects[v.as_obj() as usize].native = Some(Native::GraphicsShader(Box::new(shader)));
    set_matrix(vm, &[v])
}
pub(super) fn bitmap_shader(vm: &mut Vm, a: &[JValue]) -> R {
    dimensions(vm, a[1])?;
    let modes = [ordinal(vm, a[2])?, ordinal(vm, a[3])?];
    install(
        vm,
        a[0],
        GraphicsShader::Image {
            bitmap: a[1].as_obj(),
            modes,
        },
    )
}
pub(super) fn gradient(vm: &mut Vm, a: &[JValue], radial: bool, array: bool) -> R {
    let start = [float_of(vm, a[1]), float_of(vm, a[2])];
    let end = [
        float_of(vm, a[3]),
        if radial { 0. } else { float_of(vm, a[4]) },
    ];
    if radial && !(end[0] > 0.) {
        return Err(iae(vm, "radius must be positive"));
    }
    let i = if radial { 4 } else { 5 };
    let mode = ordinal(vm, a[i + 2])?;
    let stops = if array {
        require_payload!(vm, a[i] => Native::Array(ArrayData::Int(colors)));
        if !(2..=4096).contains(&colors.len()) {
            return Err(iae(vm, "invalid gradient color count"));
        }
        let positions = match payload(vm, a[i + 1]) {
            Some(Native::Array(ArrayData::Float(v))) if v.len() == colors.len() => Some(v),
            _ if a[i + 1].is_null_ref() => None,
            _ => return Err(iae(vm, "gradient positions must match colors")),
        };
        let mut stops = Vec::with_capacity(colors.len());
        let mut prev = 0.;
        for (j, &color) in colors.iter().enumerate() {
            let pos = positions.map_or(j as f32 / (colors.len() - 1) as f32, |p| p[j]);
            if !pos.is_finite() {
                return Err(iae(vm, "invalid gradient position"));
            }
            prev = pos.clamp(prev, 1.);
            stops.push((prev, color as u32));
        }
        stops
    } else {
        vec![(0., a[i].as_int() as u32), (1., a[i + 1].as_int() as u32)]
    };
    install(
        vm,
        a[0],
        GraphicsShader::Gradient {
            start,
            end,
            radial,
            mode,
            stops,
        },
    )
}

pub(super) struct Brush {
    color: u32,
    shader: Option<Box<GraphicsShader>>,
    matrix: [f32; 4],
    bounds: [i32; 4],
    snapshot: Option<Vec<u32>>,
}
impl Brush {
    pub(super) fn paint(
        vm: &mut Vm,
        canvas: JValue,
        paint: JValue,
        color: u32,
    ) -> Result<Self, NatErr> {
        let v = field(vm, paint, "shader");
        let shader = match payload(vm, v) {
            Some(Native::GraphicsShader(s)) => Some(s.clone()),
            _ => None,
        };
        let mut brush = Self {
            color,
            shader,
            matrix: matrix(vm, v),
            bounds: [0; 4],
            snapshot: None,
        };
        if let Some(GraphicsShader::Image { bitmap, .. }) = brush.shader.as_deref() {
            let value = JValue::Obj(*bitmap);
            brush.bounds = dimensions(vm, value)?.map(|v| v as i32);
            brush.snapshot = snapshot(vm, canvas, value)?;
        }
        Ok(brush)
    }
    pub(super) fn image(
        vm: &mut Vm,
        canvas: JValue,
        v: JValue,
        matrix: [f32; 4],
        bounds: [i32; 4],
        alpha: u32,
    ) -> Result<Self, NatErr> {
        Ok(Self {
            color: alpha << 24,
            shader: Some(Box::new(GraphicsShader::Image {
                bitmap: v.as_obj(),
                modes: [0; 2],
            })),
            matrix,
            bounds,
            snapshot: snapshot(vm, canvas, v)?,
        })
    }
    pub(super) fn sample(&self, vm: &Vm, p: Point, filter: bool) -> u32 {
        let Some(shader) = self.shader.as_deref() else {
            return self.color;
        };
        let [sx, sy, dx, dy] = self.matrix;
        if sx == 0. || sy == 0. {
            return 0;
        }
        let (x, y) = ((p.x - dx) / sx, (p.y - dy) / sy);
        let value = match shader {
            GraphicsShader::Gradient {
                start: [x0, y0],
                end: [x1, y1],
                radial,
                mode,
                stops,
            } => {
                let (u, v) = (x - x0, y - y0);
                let (a, b) = (x1 - x0, y1 - y0);
                let t = if *radial {
                    u.hypot(v) / x1
                } else if a == 0. && b == 0. {
                    1.
                } else {
                    (u * a + v * b) / (a * a + b * b)
                };
                let Some(t) = tile(t, *mode) else { return 0 };
                let j = stops.partition_point(|(pos, _)| *pos <= t);
                if j == 0 {
                    stops[0].1
                } else if j == stops.len() {
                    stops[j - 1].1
                } else {
                    let (l, c) = stops[j - 1];
                    let (r, d) = stops[j];
                    mix(c, d, (t - l) / (r - l))
                }
            }
            GraphicsShader::Image { bitmap, modes } => {
                let Some(Native::Bitmap { width, pixels, .. }) = payload(vm, JValue::Obj(*bitmap))
                else {
                    return 0;
                };
                let pixels = self.snapshot.as_ref().unwrap_or(pixels);
                let [l, t, r, b] = self.bounds;
                let pixel = |u: f32, v: f32| {
                    let coord = |n: f32, lo: i32, hi: i32, mode: i32| {
                        let size = (hi - lo) as f32;
                        tile((n.floor() + 0.5 - lo as f32) / size, mode)
                            .map(|p| lo + (p * size).floor().min(size - 1.) as i32)
                    };
                    let Some(i) = coord(u, l, r, modes[0]) else {
                        return 0;
                    };
                    let Some(j) = coord(v, t, b, modes[1]) else {
                        return 0;
                    };
                    if i < 0 || j < 0 {
                        return 0;
                    }
                    pixels
                        .get(j as usize * *width as usize + i as usize)
                        .copied()
                        .unwrap_or(0)
                };
                if filter {
                    let (u, v) = (x - 0.5, y - 0.5);
                    let f = u - u.floor();
                    mix(
                        mix(pixel(u, v), pixel(u + 1., v), f),
                        mix(pixel(u, v + 1.), pixel(u + 1., v + 1.), f),
                        v - v.floor(),
                    )
                } else {
                    pixel(x, y)
                }
            }
        };
        opacity(value, self.color >> 24)
    }
}
fn snapshot(vm: &mut Vm, canvas: JValue, v: JValue) -> Result<Option<Vec<u32>>, NatErr> {
    if canvas_bitmap_id(vm, canvas)? != v.as_obj() {
        return Ok(None);
    }
    require_payload!(vm, v => Native::Bitmap { pixels, .. });
    let n = pixels.len();
    if vm.check_array_allocation("I", n).is_err() {
        return Err(bitmap_allocation_error(vm));
    }
    Ok(Some(bitmap_parts(vm, v)?.2))
}
