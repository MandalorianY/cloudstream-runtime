//! Headless Compose brushes and vector geometry. The VM owns the value
//! graph; constructing an icon does not require a draw surface.
use super::*;
use JValue::{Float, Int, Long, Null};

const VECTOR: &str = "Landroidx/compose/ui/graphics/vector/ImageVector;";
const PATH: &str = "Landroidx/compose/ui/graphics/vector/VectorPath;";
const BRUSH: &str = "Landroidx/compose/ui/graphics/Brush;";
const MAX_NODES: usize = 4096;

pub(super) fn available(class: &str) -> bool {
    matches!(
        class,
        "ui/graphics/Brush;"
            | "ui/graphics/Brush$Companion;"
            | "ui/graphics/SolidColor;"
            | "ui/graphics/StrokeCap;"
            | "ui/graphics/StrokeCap$Companion;"
            | "ui/graphics/StrokeJoin;"
            | "ui/graphics/StrokeJoin$Companion;"
            | "ui/graphics/vector/ImageVector;"
            | "ui/graphics/vector/ImageVector$Builder;"
            | "ui/graphics/vector/PathParser;"
    )
}

fn solid(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "color", a[1]);
    Ok(Null)
}

fn gradient(vm: &mut Vm, a: &[JValue]) -> R {
    let colors = list(vm, a[1]);
    if !(2..=MAX_NODES).contains(&colors.len()) {
        return Err(failure(vm, "invalid gradient color count"));
    }
    let colors = array(vm, colors)?;
    let value = opaque(vm, BRUSH)?;
    set(vm, value, "colors", colors);
    let mask = a[5].as_int();
    for (index, (key, default)) in [
        ("start", Long(0)),
        ("end", Long(0x7f8000007f800000)),
        ("tileMode", Int(0)),
    ]
    .into_iter()
    .enumerate()
    {
        set(
            vm,
            value,
            key,
            if mask & (2 << index) == 0 {
                a[index + 2]
            } else {
                default
            },
        );
    }
    Ok(value)
}

// DEX may pass either a typed float or raw const bits.
fn scalar(vm: &mut Vm, value: JValue) -> R {
    match value {
        Int(bits) => Ok(Float(f32::from_bits(bits as u32))),
        Float(_) => Ok(value),
        _ => Err(failure(vm, "invalid vector scalar")),
    }
}

fn builder(vm: &mut Vm, a: &[JValue]) -> R {
    let mask = a[9].as_int();
    let value = opaque(vm, VECTOR)?;
    let name = if mask & 1 == 0 {
        a[1]
    } else {
        vm.alloc_string("")
    };
    set(vm, value, "name", name);
    for (key, input) in [
        "defaultWidth",
        "defaultHeight",
        "viewportWidth",
        "viewportHeight",
    ]
    .into_iter()
    .zip(&a[2..6])
    {
        let field = scalar(vm, *input)?;
        set(vm, value, key, field);
    }
    for (index, (key, default)) in [
        ("tintColor", Long(16)),
        ("tintBlendMode", Int(5)),
        ("autoMirror", Int(0)),
    ]
    .into_iter()
    .enumerate()
    {
        set(
            vm,
            value,
            key,
            if mask & (32 << index) == 0 {
                a[index + 6]
            } else {
                default
            },
        );
    }
    let paths = array(vm, vec![])?;
    set(vm, value, "paths", paths);
    set(vm, a[0], "pending", value);
    Ok(Null)
}

fn pending(vm: &mut Vm, builder: JValue) -> R {
    let value = get(vm, builder, "pending");
    if value.is_null_ref() {
        return Err(failure(vm, "vector builder already consumed"));
    }
    Ok(value)
}

fn build(vm: &mut Vm, a: &[JValue]) -> R {
    let result = pending(vm, a[0])?;
    set(vm, a[0], "pending", Null);
    Ok(result)
}

fn add_path(vm: &mut Vm, a: &[JValue]) -> R {
    let value = pending(vm, a[0])?;
    let paths = get(vm, value, "paths");
    let nodes = list(vm, a[1]);
    if a[1].is_null_ref() || nodes.len() > MAX_NODES {
        return Err(failure(vm, "invalid path node list"));
    }
    let path = opaque(vm, PATH)?;
    let snapshot = array(vm, nodes)?;
    set(vm, path, "pathData", snapshot);
    let mask = a[15].as_int();
    let defaults = [
        ("pathFillType", Int(0)),
        ("name", vm.alloc_string("")),
        ("fill", Null),
        ("fillAlpha", Float(1.)),
        ("stroke", Null),
        ("strokeAlpha", Float(1.)),
        ("strokeLineWidth", Float(0.)),
        ("strokeLineCap", Int(0)),
        ("strokeLineJoin", Int(0)),
        ("strokeLineMiter", Float(4.)),
        ("trimPathStart", Float(0.)),
        ("trimPathEnd", Float(1.)),
        ("trimPathOffset", Float(0.)),
    ];
    for (index, (key, default)) in defaults.into_iter().enumerate() {
        let input = a[index + 2];
        let field = if mask & (2 << index) != 0 {
            default
        } else if matches!(default, Float(_)) {
            scalar(vm, input)?
        } else {
            input
        };
        set(vm, path, key, field);
    }
    let Some(Native::List(items)) = &vm.arena.objects[paths.as_obj() as usize].native else {
        return Err(failure(vm, "invalid vector paths"));
    };
    if items.len() >= 1024 {
        return Err(failure(vm, "vector path limit"));
    }
    invoke(vm, paths, "add", "(Ljava/lang/Object;)Z", vec![path])?;
    Ok(a[0])
}

fn separator(c: char) -> bool {
    c.is_ascii_whitespace() || c == ','
}
fn number(s: &mut &str) -> Option<f32> {
    *s = s.trim_start_matches(separator);
    let bytes = s.as_bytes();
    let mut end = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
    }
    if bytes.get(end) == Some(&b'.') {
        end += 1;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        end += 1;
        if matches!(bytes.get(end), Some(b'+' | b'-')) {
            end += 1;
        }
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
    }
    let n = s[..end].parse::<f32>().ok()?;
    *s = &s[end..];
    n.is_finite().then_some(n)
}

// SVG command groups repeat implicitly. Extra MoveTo coordinates are lines.
fn parse(vm: &mut Vm, mut input: &str) -> R {
    let mut nodes = vec![];
    let mut command = ' ';
    loop {
        input = input.trim_start_matches(separator);
        let Some(first) = input.chars().next() else {
            break;
        };
        if nodes.len() >= MAX_NODES {
            return Err(failure(vm, "vector node limit"));
        }
        if first.is_ascii_alphabetic() {
            command = first;
            input = &input[1..];
        }
        let (kind, arity) = match command.to_ascii_uppercase() {
            'M' => ("MoveTo", 2),
            'L' => ("LineTo", 2),
            'H' => ("HorizontalTo", 1),
            'V' => ("VerticalTo", 1),
            'C' => ("CurveTo", 6),
            'S' => ("ReflectiveCurveTo", 4),
            'Q' => ("QuadTo", 4),
            'T' => ("ReflectiveQuadTo", 2),
            'A' => ("ArcTo", 7),
            'Z' => ("Close", 0),
            _ => return Err(failure(vm, "invalid vector command")),
        };
        let relative = if command.is_ascii_lowercase() && arity != 0 {
            "Relative"
        } else {
            ""
        };
        let node = opaque(
            vm,
            &format!("Landroidx/compose/ui/graphics/vector/PathNode${relative}{kind};"),
        )?;
        for i in 0..arity {
            let value = if arity == 7 && matches!(i, 3 | 4) {
                input = input.trim_start_matches(separator);
                let Some(&flag @ (b'0' | b'1')) = input.as_bytes().first() else {
                    return Err(failure(vm, "invalid arc flag"));
                };
                input = &input[1..];
                Int(i32::from(flag - b'0'))
            } else {
                Float(number(&mut input).ok_or_else(|| failure(vm, "invalid vector coordinate"))?)
            };
            set(vm, node, &i.to_string(), value);
        }
        nodes.push(node);
        command = match command {
            'M' => 'L',
            'm' => 'l',
            'z' | 'Z' => ' ',
            other => other,
        };
    }
    array(vm, nodes)
}

fn parse_path(vm: &mut Vm, a: &[JValue]) -> R {
    let input = text(vm, a[1]);
    if a[1].is_null_ref() || input.len() > 65536 {
        return Err(failure(vm, "invalid vector path length"));
    }
    let nodes = parse(vm, &input)?;
    set(vm, a[0], "nodes", nodes);
    Ok(a[0])
}

pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<Binding> {
    Some(match (class,name,sig){
        ("ui/graphics/Brush$Companion;","linearGradient-mHitzGk$default","(Landroidx/compose/ui/graphics/Brush$Companion;Ljava/util/List;JJIILjava/lang/Object;)Landroidx/compose/ui/graphics/Brush;")=>(false,gradient),
        ("ui/graphics/SolidColor;","<init>","(JLkotlin/jvm/internal/DefaultConstructorMarker;)V")=>(true,solid),
        ("ui/graphics/SolidColor;","getValue-0d7_KjU","()J")=>(true,|vm,a|Ok(get(vm,a[0],"color"))),
        ("ui/graphics/StrokeCap$Companion;","getRound-KaPHkGw","()I") |
        ("ui/graphics/StrokeJoin$Companion;","getRound-LxFBmk8","()I")=>(true,|_,_|Ok(Int(1))),
        ("ui/graphics/StrokeCap;"|"ui/graphics/StrokeJoin;","constructor-impl","(I)I")=>(false,|_,a|Ok(a[0])),
        ("ui/graphics/vector/ImageVector$Builder;","<init>","(Ljava/lang/String;FFFFJIZILkotlin/jvm/internal/DefaultConstructorMarker;)V")=>(true,builder),
        ("ui/graphics/vector/ImageVector$Builder;","addPath-oIyEayM$default","(Landroidx/compose/ui/graphics/vector/ImageVector$Builder;Ljava/util/List;ILjava/lang/String;Landroidx/compose/ui/graphics/Brush;FLandroidx/compose/ui/graphics/Brush;FFIIFFFFILjava/lang/Object;)Landroidx/compose/ui/graphics/vector/ImageVector$Builder;")=>(false,add_path),
        ("ui/graphics/vector/ImageVector$Builder;","build","()Landroidx/compose/ui/graphics/vector/ImageVector;")=>(true,build),
        ("ui/graphics/vector/ImageVector;","getName","()Ljava/lang/String;")=>(true,|vm,a|Ok(get(vm,a[0],"name"))),
        ("ui/graphics/vector/ImageVector;","getViewportWidth","()F")=>(true,|vm,a|Ok(get(vm,a[0],"viewportWidth"))),
        ("ui/graphics/vector/ImageVector;","getViewportHeight","()F")=>(true,|vm,a|Ok(get(vm,a[0],"viewportHeight"))),
        ("ui/graphics/vector/PathParser;","<init>","()V")=>(true,|vm,a|{
            let nodes=array(vm,vec![])?;
            set(vm,a[0],"nodes",nodes);
            Ok(Null)
        }),
        ("ui/graphics/vector/PathParser;","parsePathString","(Ljava/lang/String;)Landroidx/compose/ui/graphics/vector/PathParser;")=>(true,parse_path),
        ("ui/graphics/vector/PathParser;","toNodes","()Ljava/util/List;")=>(true,|vm,a|Ok(get(vm,a[0],"nodes"))),
        _=>return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_groups_relative_commands_and_invalid_numbers() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let data = parse(&mut vm, "m.5-2 2E+1.3 A1 3 0 01 5 7z").unwrap();
        let nodes = list(&vm, data);
        assert_eq!(nodes.len(), 4);
        assert_eq!(get(&vm, nodes[0], "0"), Float(0.5));
        assert_eq!(get(&vm, nodes[0], "1"), Float(-2.));
        assert_eq!(get(&vm, nodes[1], "0"), Float(20.));
        assert_eq!(get(&vm, nodes[2], "4"), Int(1));
        for path in ["M1.3", "Q. 2", "L1e100 0", "z1", "H1e", "A1 2 3 4 5 6 7"] {
            assert!(parse(&mut vm, path).is_err());
        }
    }

    #[test]
    fn vector_snapshot_retains_brush_style_defaults_and_consumes_builder() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let owner = opaque(
            &mut vm,
            "Landroidx/compose/ui/graphics/vector/ImageVector$Builder;",
        )
        .unwrap();
        let name = vm.alloc_string("fixture");
        let dim = Float(24.);
        builder(
            &mut vm,
            &[
                owner,
                name,
                dim,
                dim,
                dim,
                dim,
                Long(0),
                Int(0),
                Int(0),
                Int(224),
                Null,
            ],
        )
        .unwrap();
        let data = parse(&mut vm, "M1,3 L11,4 L16,8").unwrap();
        let paint = opaque(&mut vm, "Landroidx/compose/ui/graphics/SolidColor;").unwrap();
        solid(&mut vm, &[paint, Long(-1_i64 << 32), Null]).unwrap();
        let args = [
            owner,
            data,
            Int(0),
            Null,
            Null,
            Int(0),
            paint,
            Int(0),
            Int(2.6_f32.to_bits() as i32),
            Int(1),
            Int(1),
            Int(0),
            Int(0),
            Int(0),
            Int(0),
            Int(0x3c5e),
            Null,
        ];
        assert_eq!(add_path(&mut vm, &args).unwrap(), owner);
        let icon = build(&mut vm, &[owner]).unwrap();
        assert!(build(&mut vm, &[owner]).is_err());
        assert!(add_path(&mut vm, &args).is_err());
        vm.gc(&[icon.as_obj()]);
        let path = list(&vm, get(&vm, icon, "paths"))[0];
        assert_eq!(get(&vm, icon, "name"), name);
        assert_eq!(get(&vm, icon, "tintColor"), Long(16));
        assert_eq!(get(&vm, path, "strokeLineWidth"), Float(2.6));
        assert_eq!(get(&vm, path, "strokeLineMiter"), Float(4.));
        assert_eq!(get(&vm, path, "strokeAlpha"), Float(1.));
        assert_eq!(
            get(&vm, get(&vm, path, "stroke"), "color"),
            Long(-1_i64 << 32)
        );
        assert_eq!(list(&vm, get(&vm, path, "pathData")).len(), 3);
    }

    #[test]
    fn gradient_stores_stops_coordinates_and_tiling() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let colors = array(&mut vm, vec![Long(0), Long(1)]).unwrap();
        let value = gradient(
            &mut vm,
            &[Null, colors, Long(7), Long(3), Int(2), Int(4), Null],
        )
        .unwrap();
        assert_eq!(get(&vm, value, "start"), Long(7));
        assert_eq!(get(&vm, value, "end"), Long(0x7f8000007f800000));
        assert_eq!(get(&vm, value, "tileMode"), Int(2));
        assert_eq!(list(&vm, get(&vm, value, "colors")), list(&vm, colors));
    }
}
