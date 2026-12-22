use super::*;
use JValue::{Float as F, Int as I, Null};

fn new(vm: &mut Vm, class: &str, sig: &str, args: Vec<JValue>) -> JValue {
    let cls = vm.ensure_class_by_desc(class).unwrap();
    let value = JValue::Obj(vm.alloc_instance(cls).unwrap());
    vm.invoke_virtual_args(value, "<init>", sig, args).unwrap();
    value
}
fn setup(w: i32, h: i32) -> (Vm, JValue, JValue, JValue) {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let bitmap = bitmap_alloc(&mut vm, w, h, vec![0; (w * h) as usize]).unwrap();
    let canvas = new(
        &mut vm,
        CANVAS,
        "(Landroid/graphics/Bitmap;)V",
        vec![bitmap],
    );
    let paint = new(&mut vm, PAINT, "(I)V", vec![I(1)]);
    (vm, bitmap, canvas, paint)
}
fn pixel(vm: &Vm, b: JValue, x: usize, y: usize) -> u32 {
    let Some(Native::Bitmap { pixels, width, .. }) = payload(vm, b) else {
        panic!("bitmap")
    };
    pixels[y * *width as usize + x]
}
fn mode(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Landroid/graphics/Shader$TileMode;",
        Native::Enum {
            name: "CLAMP".into(),
            ordinal: 0,
        },
    )
    .unwrap()
}
fn fill(vm: &mut Vm, canvas: JValue, paint: JValue, w: f32, h: f32) {
    vm.invoke_virtual_args(
        canvas,
        "drawRect",
        "(FFFFLandroid/graphics/Paint;)V",
        vec![F(0.), F(0.), F(w), F(h), paint],
    )
    .unwrap();
}
#[test]
fn scaled_crop_and_alpha_respect_canvas_stack_and_tile_boundary() {
    let (mut vm, b, c, p) = setup(140, 12);
    let src = bitmap_alloc(&mut vm, 2, 1, vec![0xffff0000, 0x800000ff]).unwrap();
    let r = new(
        &mut vm,
        "Landroid/graphics/Rect;",
        "(IIII)V",
        vec![I(1), I(0), I(2), I(1)],
    );
    let dst = new(&mut vm, RECT, "(FFFF)V", vec![F(0.), F(0.), F(4.), F(3.)]);
    draw_color(&mut vm, &[c, I(-1)]).unwrap();
    canvas_save(&mut vm, &[c]).unwrap();
    canvas_translate(&mut vm, &[c, F(124.), F(1.)]).unwrap();
    vm.invoke_virtual_args(c, "scale", "(FF)V", vec![F(2.), F(2.)])
        .unwrap();
    vm.invoke_virtual_args(c,"drawBitmap","(Landroid/graphics/Bitmap;Landroid/graphics/Rect;Landroid/graphics/RectF;Landroid/graphics/Paint;)V",vec![src,r,dst,Null]).unwrap();
    canvas_restore(&mut vm, &[c]).unwrap();
    fill(&mut vm, c, p, 1., 1.);
    assert_eq!(pixel(&vm, b, 0, 0), 0xff000000);
    for x in 123..133 {
        assert_eq!(
            pixel(&vm, b, x, 4),
            if (124..132).contains(&x) {
                0xff7f7fff
            } else {
                0xffffffff
            }
        );
    }
    assert_eq!(pixel(&vm, b, 125, 7), 0xffffffff);
}
#[test]
fn gradient_and_bitmap_matrix_are_paint_local() {
    let (mut vm, b, c, p) = setup(12, 12);
    let m = mode(&mut vm);
    let linear = new(
        &mut vm,
        "Landroid/graphics/LinearGradient;",
        "(FFFFIILandroid/graphics/Shader$TileMode;)V",
        vec![
            F(0.),
            F(0.),
            F(12.),
            F(0.),
            I(0xffff0000u32 as i32),
            I(0xff0000ffu32 as i32),
            m,
        ],
    );
    vm.invoke_virtual_args(
        p,
        "setShader",
        "(Landroid/graphics/Shader;)Landroid/graphics/Shader;",
        vec![linear],
    )
    .unwrap();
    fill(&mut vm, c, p, 12., 1.);
    assert!(pixel(&vm, b, 0, 0) & 255 < 16);
    assert!(pixel(&vm, b, 11, 0) & 255 > 239);
    let img = bitmap_alloc(&mut vm, 2, 1, vec![0xffee0000, 0xff0000ee]).unwrap();
    let brush=new(&mut vm,"Landroid/graphics/BitmapShader;","(Landroid/graphics/Bitmap;Landroid/graphics/Shader$TileMode;Landroid/graphics/Shader$TileMode;)V",vec![img,m,m]);
    let matrix = new(&mut vm, MATRIX, "()V", vec![]);
    set_matrix(&mut vm, &[matrix, F(2.), F(1.)]).unwrap();
    translate(&mut vm, &[matrix, F(3.), F(0.)]).unwrap();
    vm.invoke_virtual_args(
        brush,
        "setLocalMatrix",
        "(Landroid/graphics/Matrix;)V",
        vec![matrix],
    )
    .unwrap();
    set_matrix(&mut vm, &[matrix]).unwrap();
    set(&mut vm, p, "shader", brush).unwrap();
    vm.invoke_virtual_args(
        c,
        "drawCircle",
        "(FFFLandroid/graphics/Paint;)V",
        vec![F(5.), F(6.), F(3.), p],
    )
    .unwrap();
    assert_eq!(pixel(&vm, b, 4, 6), 0xffee0000);
    assert_eq!(pixel(&vm, b, 5, 6), 0xff0000ee);
    assert_eq!(pixel(&vm, b, 9, 6), 0);
}
#[test]
fn paths_and_lines_render_and_invalid_radius_is_rejected() {
    let (mut vm, b, c, p) = setup(10, 10);
    let m = mode(&mut vm);
    assert!(gradient(
        &mut vm,
        &[p, F(1.), F(1.), F(-1.), I(-1), I(0), m],
        true,
        false
    )
    .is_err());
    let path = new(&mut vm, PATH, "()V", vec![]);
    for (op, x, y) in [("moveTo", 1., 1.), ("lineTo", 8., 1.), ("lineTo", 1., 8.)] {
        vm.invoke_virtual_args(path, op, "(FF)V", vec![F(x), F(y)])
            .unwrap();
    }
    vm.invoke_virtual_args(path, "close", "()V", vec![])
        .unwrap();
    vm.invoke_virtual_args(
        c,
        "drawPath",
        "(Landroid/graphics/Path;Landroid/graphics/Paint;)V",
        vec![path, p],
    )
    .unwrap();
    assert_eq!(pixel(&vm, b, 2, 2), 0xff000000);
    assert_eq!(pixel(&vm, b, 7, 7), 0);
    vm.invoke_virtual_args(
        c,
        "drawLine",
        "(FFFFLandroid/graphics/Paint;)V",
        vec![F(0.), F(8.5), F(10.), F(8.5), p],
    )
    .unwrap();
    assert_eq!(pixel(&vm, b, 7, 8), 0xff000000);
}
#[cfg(vm_graphics)]
#[test]
fn shaped_text_matches_metrics_bounds_and_baseline() {
    let (mut vm, b, c, p) = setup(160, 48);
    let text = vm.alloc_string("Title 42");
    let w = vm
        .invoke_virtual_args(p, "measureText", "(Ljava/lang/String;)F", vec![text])
        .unwrap();
    assert!(float_of(&vm, w) > 30.);
    vm.invoke_virtual_args(p, "setLetterSpacing", "(F)V", vec![F(0.1)])
        .unwrap();
    let spaced = vm
        .invoke_virtual_args(p, "measureText", "(Ljava/lang/String;)F", vec![text])
        .unwrap();
    assert!(float_of(&vm, spaced) > float_of(&vm, w));
    let metrics = vm
        .invoke_virtual_args(
            p,
            "getFontMetrics",
            "()Landroid/graphics/Paint$FontMetrics;",
            vec![],
        )
        .unwrap();
    assert!(float_of(&vm, field(&vm, metrics, "ascent")) < 0.);
    assert!(float_of(&vm, field(&vm, metrics, "descent")) > 0.);
    let r = new(&mut vm, "Landroid/graphics/Rect;", "()V", vec![]);
    vm.invoke_virtual_args(
        p,
        "getTextBounds",
        "(Ljava/lang/String;IILandroid/graphics/Rect;)V",
        vec![text, I(0), I(8), r],
    )
    .unwrap();
    assert!(bounds(&vm, r)[1] < 0.);
    vm.invoke_virtual_args(
        c,
        "drawText",
        "(Ljava/lang/String;FFLandroid/graphics/Paint;)V",
        vec![text, F(80.), F(30.), p],
    )
    .unwrap();
    let ink = |x: usize| (14..31).any(|y| pixel(&vm, b, x, y) != 0);
    assert!((80..128).any(ink));
    assert!((128..160).any(ink));
    assert!(!(0..79).any(ink));
}

#[test]
fn radial_stops_and_paint_alpha_apply_to_rounded_bounds() {
    let (mut vm, b, c, p) = setup(13, 13);
    let colors = alloc_arr(&mut vm, "I", 3, || {
        ArrayData::Int(vec![
            0xffff0000u32 as i32,
            0xff00ff00u32 as i32,
            0xff0000ffu32 as i32,
        ])
    })
    .unwrap();
    let stops = alloc_arr(&mut vm, "F", 3, || ArrayData::Float(vec![0., 0.25, 1.])).unwrap();
    let m = mode(&mut vm);
    let shader = new(
        &mut vm,
        "Landroid/graphics/RadialGradient;",
        "(FFF[I[FLandroid/graphics/Shader$TileMode;)V",
        vec![F(6.5), F(6.5), F(4.), colors, stops, m],
    );
    let r = new(&mut vm, RECT, "(FFFF)V", vec![F(0.), F(0.), F(13.), F(13.)]);
    vm.invoke_virtual_args(r, "inset", "(FF)V", vec![F(1.), F(1.)])
        .unwrap();
    vm.invoke_virtual_args(p, "setAlpha", "(I)V", vec![I(128)])
        .unwrap();
    set(&mut vm, p, "shader", shader).unwrap();
    vm.invoke_virtual_args(
        c,
        "drawRoundRect",
        "(Landroid/graphics/RectF;FFLandroid/graphics/Paint;)V",
        vec![r, F(4.), F(4.), p],
    )
    .unwrap();
    assert_eq!(pixel(&vm, b, 6, 6), 0x80ff0000);
    assert_eq!(pixel(&vm, b, 7, 6), 0x8000ff00);
    assert_eq!(pixel(&vm, b, 10, 6), 0x800000ff);
    assert_eq!(pixel(&vm, b, 1, 1), 0);
}
#[test]
fn filtered_scaling_and_overlapping_self_draw_use_original_pixels() {
    let (mut vm, b, c, p) = setup(260, 1);
    let src = bitmap_alloc(&mut vm, 2, 1, vec![0xff000000, 0xffffffff]).unwrap();
    let dst = new(&mut vm, RECT, "(FFFF)V", vec![F(0.), F(0.), F(4.), F(1.)]);
    vm.invoke_virtual_args(p, "setFilterBitmap", "(Z)V", vec![I(1)])
        .unwrap();
    draw_bitmap(&mut vm, &[c, src, Null, dst, p]).unwrap();
    assert_eq!(pixel(&vm, b, 1, 0), 0xff404040);
    assert_eq!(pixel(&vm, b, 2, 0), 0xffbfbfbf);
    draw_xy(&mut vm, &[c, b, F(128.), F(0.), Null]).unwrap();
    assert_eq!(pixel(&vm, b, 129, 0), 0xff404040);
    assert_eq!(pixel(&vm, b, 257, 0), 0);
}
#[test]
fn scaled_bitmap_exports_decodable_images_to_requested_stream() {
    let (mut vm, b, c, _) = setup(4, 4);
    draw_color(&mut vm, &[c, I(0xffcc4411u32 as i32)]).unwrap();
    let bitmap = vm
        .invoke_static(
            "Landroid/graphics/Bitmap;",
            "createScaledBitmap",
            "(Landroid/graphics/Bitmap;IIZ)Landroid/graphics/Bitmap;",
            vec![b, I(12), I(8), I(1)],
        )
        .unwrap();
    assert_eq!(pixel(&vm, bitmap, 11, 7), 0xffcc4411);
    for ordinal in [1, 0] {
        if ordinal == 0 && !cfg!(vm_graphics) {
            continue;
        }
        let format = alloc(
            &mut vm,
            "Landroid/graphics/Bitmap$CompressFormat;",
            Native::Enum {
                name: "format".into(),
                ordinal,
            },
        )
        .unwrap();
        let stream = alloc(
            &mut vm,
            "Ljava/io/ByteArrayOutputStream;",
            Native::ByteArrayOutputStream(vec![]),
        )
        .unwrap();
        let result = vm
            .invoke_virtual_args(
                bitmap,
                "compress",
                "(Landroid/graphics/Bitmap$CompressFormat;ILjava/io/OutputStream;)Z",
                vec![format, I(95), stream],
            )
            .unwrap();
        assert_eq!(result, I(1));
        let Some(Native::ByteArrayOutputStream(data)) = payload(&vm, stream) else {
            panic!("output")
        };
        if ordinal == 0 {
            assert!(data.starts_with(&[255, 216]));
        }
        let (w, h, bytes) = decode_image_rgba(data).unwrap();
        assert_eq!((w, h), (12, 8));
        assert!(bytes[0].abs_diff(204) < 5);
        assert!(bytes[2].abs_diff(17) < 5);
        assert!(bitmap_compress(&mut vm, &[bitmap, format, I(101), stream]).is_err());
    }
}

#[test]
fn png_decode_normalizes_to_rgba8() {
    use png::BitDepth::{Eight, Sixteen};
    use png::ColorType::{Grayscale, GrayscaleAlpha, Indexed, Rgb, Rgba};

    for (color, depth, data, expected) in [
        (Rgb, Eight, &[1, 2, 3][..], [1, 2, 3, 255]),
        (Rgba, Eight, &[1, 2, 3, 4], [1, 2, 3, 4]),
        (Grayscale, Eight, &[42], [42, 42, 42, 255]),
        (GrayscaleAlpha, Eight, &[42, 12], [42, 42, 42, 12]),
        (Indexed, Eight, &[0], [1, 2, 3, 12]),
        (Rgba, Sixteen, &[1, 9, 2, 8, 3, 7, 4, 6], [1, 2, 3, 4]),
    ] {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(color);
        encoder.set_depth(depth);
        if color == Indexed {
            encoder.set_palette(vec![1, 2, 3]);
            encoder.set_trns(vec![12]);
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(data).unwrap();
        writer.finish().unwrap();
        assert_eq!(
            decode_image_rgba(&bytes).unwrap(),
            (1, 1, expected.to_vec())
        );
    }
}

#[test]
fn path_measure_tracks_cubic_distance_tangent_reset_and_closure() {
    let (mut vm, _, _, _) = setup(2, 2);
    let path = new(&mut vm, PATH, "()V", vec![]);
    let m = new(&mut vm, "Landroid/graphics/PathMeasure;", "()V", vec![]);
    let length = |vm: &mut Vm| vm.invoke_virtual(m, "getLength", "()F").unwrap();
    assert_eq!(length(&mut vm), F(0.));
    vm.invoke_virtual_args(path, "moveTo", "(FF)V", vec![F(0.), F(0.)])
        .unwrap();
    vm.invoke_virtual_args(
        path,
        "cubicTo",
        "(FFFFFF)V",
        vec![F(0.), F(100.), F(100.), F(100.), F(100.), F(0.)],
    )
    .unwrap();
    let bind = |vm: &mut Vm, closed| {
        vm.invoke_virtual_args(
            m,
            "setPath",
            "(Landroid/graphics/Path;Z)V",
            vec![path, I(closed)],
        )
        .unwrap()
    };
    bind(&mut vm, 0);
    let F(distance) = length(&mut vm) else {
        panic!("missing length")
    };
    assert!((distance - 200.).abs() < 0.5);
    let p = alloc_arr(&mut vm, "F", 2, || ArrayData::Float(vec![0.; 2])).unwrap();
    let t = alloc_arr(&mut vm, "F", 2, || ArrayData::Float(vec![0.; 2])).unwrap();
    assert_eq!(
        vm.invoke_virtual_args(m, "getPosTan", "(F[F[F)Z", vec![F(distance / 2.), p, t])
            .unwrap(),
        I(1)
    );
    for (out, x, y) in [(p, 50., 75.), (t, 1., 0.)] {
        let Some(Native::Array(ArrayData::Float(v))) = payload(&vm, out) else {
            panic!("missing values")
        };
        assert!((v[0] - x).abs() < 0.1 && (v[1] - y).abs() < 0.1);
    }
    bind(&mut vm, 1);
    assert_eq!(length(&mut vm), F(distance + 100.));
    vm.invoke_virtual(path, "reset", "()V").unwrap();
    bind(&mut vm, 0);
    assert_eq!(
        vm.invoke_virtual_args(m, "getPosTan", "(F[F[F)Z", vec![F(0.), p, t])
            .unwrap(),
        I(0)
    );
}

#[test]
fn transform_moves_every_control_point_and_rejects_overflow_atomically() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let path = new(&mut vm, PATH, "()V", vec![]);
    let matrix = new(&mut vm, MATRIX, "()V", vec![]);
    for (name, signature, args) in [
        ("moveTo", "(FF)V", vec![F(0.), F(0.)]),
        ("quadTo", "(FFFF)V", vec![F(1.), F(2.), F(3.), F(4.)]),
        (
            "cubicTo",
            "(FFFFFF)V",
            vec![F(5.), F(6.), F(7.), F(8.), F(9.), F(10.)],
        ),
        ("close", "()V", vec![]),
    ] {
        vm.invoke_virtual_args(path, name, signature, args).unwrap();
    }
    vm.invoke_virtual_args(matrix, "setScale", "(FF)V", vec![F(-2.), F(3.)])
        .unwrap();
    vm.invoke_virtual_args(matrix, "postTranslate", "(FF)Z", vec![F(3.), F(-1.)])
        .unwrap();
    let apply = |vm: &mut Vm| {
        vm.invoke_virtual_args(
            path,
            "transform",
            "(Landroid/graphics/Matrix;)V",
            vec![matrix],
        )
    };
    apply(&mut vm).unwrap();
    let check = |vm: &Vm| {
        let Some(Native::GraphicsPath(items)) = payload(vm, path) else {
            panic!("path")
        };
        assert_eq!(items[0], [0., 3., -1., 0., 0., 0., 0.]);
        assert_eq!(items[1], [2., 1., 5., -3., 11., 0., 0.]);
        assert_eq!(items[2], [4., -7., 17., -11., 23., -15., 29.]);
        assert_eq!(items[3], [3., 0., 0., 0., 0., 0., 0.]);
    };
    check(&vm);
    vm.invoke_virtual_args(matrix, "setScale", "(FF)V", vec![F(1.), F(50_000.)])
        .unwrap();
    assert!(apply(&mut vm).is_err());
    check(&vm);
}

#[test]
fn integer_fields_drive_copies_and_rectf_drawing() {
    let (mut vm, b, c, p) = setup(12, 12);
    let r = new(
        &mut vm,
        "Landroid/graphics/Rect;",
        "(IIII)V",
        vec![I(2), I(1), I(9), I(10)],
    );
    assert_eq!(field(&vm, r, "left"), I(2));
    assert!(vm.instance_field_set(r.as_obj(), "right", I(6)));
    let rf = new(&mut vm, RECT, "(Landroid/graphics/Rect;)V", vec![r]);
    assert_eq!(
        vm.invoke_virtual_args(rf, "width", "()F", vec![]).unwrap(),
        F(4.)
    );
    assert_eq!(
        vm.invoke_virtual_args(rf, "height", "()F", vec![]).unwrap(),
        F(9.)
    );
    vm.invoke_virtual_args(
        c,
        "drawRect",
        "(Landroid/graphics/RectF;Landroid/graphics/Paint;)V",
        vec![rf, p],
    )
    .unwrap();
    assert_eq!(pixel(&vm, b, 5, 9), 0xff000000);
    assert_eq!(pixel(&vm, b, 6, 9), 0);
    vm.instance_field_set(r.as_obj(), "left", I(7));
    assert_eq!(
        vm.invoke_virtual_args(r, "isEmpty", "()Z", vec![]).unwrap(),
        I(1)
    );
    assert_eq!(
        vm.invoke_virtual_args(rf, "isEmpty", "()Z", vec![])
            .unwrap(),
        I(0)
    );
    vm.invoke_virtual_args(rf, "set", "(Landroid/graphics/Rect;)V", vec![r])
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(rf, "isEmpty", "()Z", vec![])
            .unwrap(),
        I(1)
    );
}
#[test]
fn paint_preserves_shader_and_color_filter_independently() {
    let (mut vm, _, _, p) = setup(1, 1);
    let filter = alloc(&mut vm, "Landroid/graphics/ColorFilter;", Native::Opaque).unwrap();
    let shader = alloc(&mut vm, SHADER, Native::Opaque).unwrap();
    vm.invoke_virtual_args(
        p,
        "setShader",
        "(Landroid/graphics/Shader;)Landroid/graphics/Shader;",
        vec![shader],
    )
    .unwrap();
    for value in [filter, Null] {
        assert_eq!(
            vm.invoke_virtual_args(
                p,
                "setColorFilter",
                "(Landroid/graphics/ColorFilter;)Landroid/graphics/ColorFilter;",
                vec![value]
            )
            .unwrap(),
            value
        );
        assert_eq!(
            vm.invoke_virtual_args(
                p,
                "getColorFilter",
                "()Landroid/graphics/ColorFilter;",
                vec![]
            )
            .unwrap(),
            value
        );
        assert_eq!(
            vm.invoke_virtual_args(p, "getShader", "()Landroid/graphics/Shader;", vec![])
                .unwrap(),
            shader
        );
    }
}
fn direction(vm: &mut Vm, name: &str) -> JValue {
    let ty = vm.intern("Landroid/graphics/Path$Direction;");
    let name = vm.intern(name);
    vm.static_field_get(crate::vm::FieldRef {
        class_desc: ty,
        name,
        ty,
    })
    .unwrap()
}

#[test]
fn rounded_clips_are_device_snapshots_and_restore_with_transform() {
    let (mut vm, b, c, p) = setup(20, 12);
    let cw = direction(&mut vm, "CW");
    let path = new(&mut vm, PATH, "()V", vec![]);
    let rect = new(&mut vm, RECT, "(FFFF)V", vec![F(0.), F(0.), F(10.), F(10.)]);
    vm.invoke_virtual_args(
        path,
        "addRoundRect",
        "(Landroid/graphics/RectF;FFLandroid/graphics/Path$Direction;)V",
        vec![rect, F(4.), F(4.), cw],
    )
    .unwrap();
    let depth = canvas_save(&mut vm, &[c]).unwrap();
    canvas_translate(&mut vm, &[c, F(4.), F(1.)]).unwrap();
    let clip = |vm: &mut Vm| {
        vm.invoke_virtual_args(c, "clipPath", "(Landroid/graphics/Path;)Z", vec![path])
            .unwrap()
    };
    assert_eq!(clip(&mut vm), I(1));
    path_init(&mut vm, &[path]).unwrap();
    draw_color(&mut vm, &[c, I(-1)]).unwrap();
    assert_eq!(pixel(&vm, b, 4, 1), 0);
    assert_eq!(pixel(&vm, b, 9, 6), 0xffffffff);
    canvas_save(&mut vm, &[c]).unwrap();
    assert_eq!(clip(&mut vm), I(0));
    // Both the empty current mask and the previous, saved mask must survive GC.
    vm.gc(&[c.as_obj(), p.as_obj()]);
    fill(&mut vm, c, p, 16., 10.);
    assert_eq!(pixel(&vm, b, 9, 6), 0xffffffff);
    canvas_restore(&mut vm, &[c]).unwrap();
    fill(&mut vm, c, p, 16., 10.);
    assert_eq!(pixel(&vm, b, 9, 6), 0xff000000);
    assert_eq!(pixel(&vm, b, 15, 6), 0);
    vm.invoke_virtual_args(c, "restoreToCount", "(I)V", vec![depth])
        .unwrap();
    fill(&mut vm, c, p, 1., 1.);
    assert_eq!(pixel(&vm, b, 0, 0), 0xff000000);
}

#[test]
fn transformed_copy_of_asymmetric_round_rect_preserves_source_and_winding() {
    let (mut vm, b, c, p) = setup(30, 12);
    let path = new(&mut vm, PATH, "()V", vec![]);
    let dest = new(&mut vm, PATH, "()V", vec![]);
    let matrix = new(&mut vm, MATRIX, "()V", vec![]);
    translate(&mut vm, &[matrix, F(15.), F(0.)]).unwrap();
    let cw = direction(&mut vm, "CW");
    let ccw = direction(&mut vm, "CCW");
    let sig = "(FFFF[FLandroid/graphics/Path$Direction;)V";
    let radii = alloc_arr(&mut vm, "F", 8, || {
        ArrayData::Float(vec![5., 5., 0., 0., 0., 0., 0., 0.])
    })
    .unwrap();
    vm.invoke_virtual_args(
        path,
        "addRoundRect",
        sig,
        vec![F(0.), F(0.), F(12.), F(12.), radii, cw],
    )
    .unwrap();
    vm.invoke_virtual_args(
        path,
        "transform",
        "(Landroid/graphics/Matrix;Landroid/graphics/Path;)V",
        vec![matrix, dest],
    )
    .unwrap();
    let short = alloc_arr(&mut vm, "F", 7, || ArrayData::Float(vec![0.; 7])).unwrap();
    assert!(vm
        .invoke_virtual_args(
            path,
            "addRoundRect",
            sig,
            vec![F(0.), F(0.), F(12.), F(12.), short, ccw]
        )
        .is_err());
    let zeros = alloc_arr(&mut vm, "F", 8, || ArrayData::Float(vec![0.; 8])).unwrap();
    vm.invoke_virtual_args(
        path,
        "addRoundRect",
        sig,
        vec![F(4.), F(4.), F(8.), F(8.), zeros, ccw],
    )
    .unwrap();
    for value in [path, dest] {
        vm.invoke_virtual_args(
            c,
            "drawPath",
            "(Landroid/graphics/Path;Landroid/graphics/Paint;)V",
            vec![value, p],
        )
        .unwrap();
    }
    assert_eq!(pixel(&vm, b, 0, 0), 0);
    assert_eq!(pixel(&vm, b, 11, 0), 0xff000000);
    assert_eq!(pixel(&vm, b, 6, 6), 0);
    assert_eq!(pixel(&vm, b, 15, 0), 0);
    assert_eq!(pixel(&vm, b, 21, 6), 0xff000000);
}

#[test]
fn bitmap_drawable_clones_share_pixels_not_bounds_and_mutate_detaches_state() {
    let (mut vm, b, _, _) = setup(4, 4);
    let d = new(
        &mut vm,
        "Landroid/graphics/drawable/BitmapDrawable;",
        "(Landroid/graphics/Bitmap;)V",
        vec![b],
    );
    let state = |vm: &mut Vm, value| {
        vm.invoke_virtual_args(
            value,
            "getConstantState",
            "()Landroid/graphics/drawable/Drawable$ConstantState;",
            vec![],
        )
        .unwrap()
    };
    let original = state(&mut vm, d);
    let copy = vm
        .invoke_virtual_args(
            original,
            "newDrawable",
            "()Landroid/graphics/drawable/Drawable;",
            vec![],
        )
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(copy, "getBitmap", "()Landroid/graphics/Bitmap;", vec![])
            .unwrap(),
        b
    );
    assert_eq!(state(&mut vm, copy), original);
    let bounds = |vm: &mut Vm, value| {
        vm.invoke_virtual_args(value, "getBounds", "()Landroid/graphics/Rect;", vec![])
            .unwrap()
    };
    let before = bounds(&mut vm, d);
    vm.invoke_virtual_args(d, "setBounds", "(IIII)V", vec![I(0), I(0), I(3), I(4)])
        .unwrap();
    assert_eq!(before, bounds(&mut vm, d));
    assert_eq!(field(&vm, before, "right"), I(3));
    let other = bounds(&mut vm, copy);
    assert_eq!(field(&vm, other, "right"), I(0));
    let mutate = |vm: &mut Vm| {
        vm.invoke_virtual_args(
            copy,
            "mutate",
            "()Landroid/graphics/drawable/Drawable;",
            vec![],
        )
        .unwrap()
    };
    assert_eq!(mutate(&mut vm), copy);
    let detached = state(&mut vm, copy);
    assert_ne!(detached, original);
    assert_eq!(mutate(&mut vm), copy);
    assert_eq!(state(&mut vm, copy), detached);
}

#[test]
fn drawable_states_use_first_match_wildcard_and_inset_bounds() {
    let (mut vm, b, _, _) = setup(6, 6);
    let list = new(
        &mut vm,
        "Landroid/graphics/drawable/StateListDrawable;",
        "()V",
        vec![],
    );
    let active = new(
        &mut vm,
        "Landroid/graphics/drawable/BitmapDrawable;",
        "(Landroid/graphics/Bitmap;)V",
        vec![b],
    );
    let fallback = new(
        &mut vm,
        "Landroid/graphics/drawable/BitmapDrawable;",
        "(Landroid/graphics/Bitmap;)V",
        vec![b],
    );
    let wrapper = new(
        &mut vm,
        "Landroid/graphics/drawable/InsetDrawable;",
        "(Landroid/graphics/drawable/Drawable;IIII)V",
        vec![active, I(1), I(2), I(3), I(4)],
    );
    let ints = |vm: &mut Vm, items: Vec<i32>| {
        alloc_arr(vm, "I", items.len(), || ArrayData::Int(items)).unwrap()
    };
    for (ids, child) in [(vec![1, -2], wrapper), (vec![], fallback)] {
        let spec = ints(&mut vm, ids);
        vm.invoke_virtual_args(
            list,
            "addState",
            "([ILandroid/graphics/drawable/Drawable;)V",
            vec![spec, child],
        )
        .unwrap();
    }
    vm.invoke_virtual_args(
        list,
        "setBounds",
        "(IIII)V",
        vec![I(10), I(20), I(30), I(40)],
    )
    .unwrap();
    let current = |vm: &mut Vm| {
        vm.invoke_virtual_args(
            list,
            "getCurrent",
            "()Landroid/graphics/drawable/Drawable;",
            vec![],
        )
        .unwrap()
    };
    assert_eq!(current(&mut vm), fallback);
    for (ids, changed, expected) in [
        (vec![1], I(1), wrapper),
        (vec![1], I(0), wrapper),
        (vec![1, 2], I(1), fallback),
    ] {
        let state = ints(&mut vm, ids);
        assert_eq!(
            vm.invoke_virtual_args(list, "setState", "([I)Z", vec![state])
                .unwrap(),
            changed
        );
        assert_eq!(current(&mut vm), expected);
    }
    let rect = vm
        .invoke_virtual_args(active, "getBounds", "()Landroid/graphics/Rect;", vec![])
        .unwrap();
    assert_eq!(rect_values(&vm, rect), [11, 22, 27, 36]);
}

#[test]
fn blur_configuration_is_retained_by_its_view() {
    let (mut vm, _, _, _) = setup(1, 1);
    let tile = mode(&mut vm);
    let effect = vm
        .invoke_static(
            "Landroid/graphics/RenderEffect;",
            "createBlurEffect",
            "(FFLandroid/graphics/Shader$TileMode;)Landroid/graphics/RenderEffect;",
            vec![F(8.), F(3.), tile],
        )
        .unwrap();
    let view = alloc(&mut vm, "Landroid/view/View;", Native::Opaque).unwrap();
    vm.invoke_virtual_args(
        view,
        "setRenderEffect",
        "(Landroid/graphics/RenderEffect;)V",
        vec![effect],
    )
    .unwrap();
    vm.gc(&[view.as_obj()]);
    assert_eq!(field(&vm, view, "renderEffect"), effect);
    assert_eq!(field(&vm, effect, "radiusX"), F(8.));
    assert_eq!(field(&vm, effect, "radiusY"), F(3.));
    assert_eq!(field(&vm, effect, "edgeTreatment"), tile);
}

#[test]
fn cyclic_inset_selection_is_rejected_before_bounds_dispatch() {
    let (mut vm, _, _, _) = setup(1, 1);
    let list = new(
        &mut vm,
        "Landroid/graphics/drawable/StateListDrawable;",
        "()V",
        vec![],
    );
    let wrapper = new(
        &mut vm,
        "Landroid/graphics/drawable/InsetDrawable;",
        "(Landroid/graphics/drawable/Drawable;IIII)V",
        vec![list, I(1), I(2), I(3), I(4)],
    );
    let wildcard = alloc_arr(&mut vm, "I", 0, || ArrayData::Int(vec![])).unwrap();
    assert!(vm
        .invoke_virtual_args(
            list,
            "addState",
            "([ILandroid/graphics/drawable/Drawable;)V",
            vec![wildcard, wrapper]
        )
        .is_err());
    assert_eq!(field(&vm, list, "selectedDrawable"), Null);
}

#[test]
fn webview_draw_scales_snapshot_and_rejects_malformed_pixels() {
    use serde_json::json;
    use std::rc::Rc;
    let (mut vm, bitmap, canvas, _) = setup(4, 2);
    vm.browser = Some(Rc::new(|r| {
        let c = &r["command"];
        if c["op"] == "create" {
            return Ok(json!({"session":"page"}));
        }
        assert_eq!(*c, json!({"op":"pagePixels","session":"page"}));
        Ok(json!({"w":2,"h":1,"viewWidth":4,"viewHeight":2,"rgba":"/wAA/wD/AP8="}))
    }));
    let page = opaque_object(&mut vm, "Landroid/webkit/WebView;").unwrap();
    vm.invoke_virtual_args(page, "<init>", "(Landroid/content/Context;)V", vec![Null])
        .unwrap();
    vm.invoke_virtual_args(canvas, "scale", "(FF)V", vec![F(0.5), F(0.5)])
        .unwrap();
    let draw = |vm: &mut Vm| {
        vm.invoke_virtual_args(page, "draw", "(Landroid/graphics/Canvas;)V", vec![canvas])
    };
    draw(&mut vm).unwrap();
    assert_eq!(pixel(&vm, bitmap, 0, 0), 0xffff0000);
    assert_eq!(pixel(&vm, bitmap, 1, 0), 0xff00ff00);
    assert_eq!(pixel(&vm, bitmap, 2, 0), 0);
    vm.browser = Some(Rc::new(|_| {
        Ok(json!({"w":1,"h":1,"viewWidth":4,"viewHeight":2,"rgba":"AAAA"}))
    }));
    assert!(draw(&mut vm).is_err());
    assert_eq!(pixel(&vm, bitmap, 0, 0), 0xffff0000);
}
