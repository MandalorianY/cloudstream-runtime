//! Material 3 value objects: preserve packed colors (including Unspecified)
//! and selection identities without flattening a palette to its current state.
use super::*;

const SLIDER: &str = "material3/SliderColors;";
const FIELD: &str = "material3/TextFieldColors;";
const ELEVATION: &str = "material3/ButtonElevation;";
const SLIDER_KEYS: [&str; 10] = [
    "Thumb",
    "ActiveTrack",
    "ActiveTick",
    "InactiveTrack",
    "InactiveTick",
    "DisabledThumb",
    "DisabledActiveTrack",
    "DisabledActiveTick",
    "DisabledInactiveTrack",
    "DisabledInactiveTick",
];
const STATES: [&str; 4] = ["Focused", "Unfocused", "Disabled", "Error"];
const PARTS: [&str; 10] = [
    "Text",
    "Container",
    "Indicator",
    "LeadingIcon",
    "TrailingIcon",
    "Label",
    "Placeholder",
    "SupportingText",
    "Prefix",
    "Suffix",
];

pub(super) fn available(class: &str) -> bool {
    matches!(class, SLIDER | FIELD | ELEVATION)
}
pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<Binding> {
    if !available(class) {
        return None;
    }
    match (class,name,sig){
      (SLIDER,"<init>","(JJJJJJJJJJLkotlin/jvm/internal/DefaultConstructorMarker;)V")=>Some((true,slider)),
      (FIELD,"<init>","(JJJJJJJJJJLandroidx/compose/foundation/text/selection/TextSelectionColors;JJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJLkotlin/jvm/internal/DefaultConstructorMarker;)V")=>Some((true,field)),
      (FIELD,"getTextSelectionColors","()Landroidx/compose/foundation/text/selection/TextSelectionColors;")=>Some((true,|vm,a|Ok(get(vm,a[0],"selection")))),
      (SLIDER|FIELD,_,"()J") if key(class,name).is_some()=>Some((true,|vm,a|{
        let (_,name,_) =vm.native_method().ok_or_else(||failure(vm,"missing color getter"))?;
        let getter=vm.str_of(name);
        let role=key(SLIDER,getter).or_else(||key(FIELD,getter)).unwrap().to_string();
        Ok(get(vm,a[0],&role))
      })),
      (ELEVATION,"<init>","(FFFFFLkotlin/jvm/internal/DefaultConstructorMarker;)V")=>Some((true,|vm,a|{
        for (key,value) in ["default","pressed","focused","hovered","disabled"].iter().zip(&a[1..]){set(vm,a[0],key,*value)}
        Ok(JValue::Null)
      })),
      (ELEVATION,"access$getPressedElevation$p","(Landroidx/compose/material3/ButtonElevation;)F")=>Some((false,|vm,a| Ok(get(vm,a[0],"pressed")))),
      (ELEVATION,"access$getHoveredElevation$p","(Landroidx/compose/material3/ButtonElevation;)F")=>Some((false,|vm,a| Ok(get(vm,a[0],"hovered")))),
      (ELEVATION,"access$getFocusedElevation$p","(Landroidx/compose/material3/ButtonElevation;)F")=>Some((false,|vm,a| Ok(get(vm,a[0],"focused")))),
      _=>None,
    }
}
fn key<'a>(class: &str, name: &'a str) -> Option<&'a str> {
    let role = name.strip_prefix("get")?.strip_suffix("Color-0d7_KjU")?;
    let valid = if class == SLIDER {
        SLIDER_KEYS.contains(&role)
    } else {
        matches!(role, "Cursor" | "ErrorCursor")
            || STATES.iter().any(|state| {
                role.strip_prefix(state)
                    .is_some_and(|part| PARTS.contains(&part))
            })
    };
    valid.then_some(role)
}
fn slider(vm: &mut Vm, a: &[JValue]) -> R {
    for (key, v) in SLIDER_KEYS.iter().zip(&a[1..]) {
        set(vm, a[0], key, *v)
    }
    Ok(JValue::Null)
}
fn field(vm: &mut Vm, a: &[JValue]) -> R {
    let mut values = a[1..].iter();
    for part in PARTS {
        if part == "Indicator" {
            for key in ["Cursor", "ErrorCursor", "selection"] {
                set(vm, a[0], key, *values.next().unwrap());
            }
        }
        for state in STATES {
            set(vm, a[0], &format!("{state}{part}"), *values.next().unwrap());
        }
    }
    Ok(JValue::Null)
}
#[test]
fn material_value_roles_preserve_long_colors_across_selection_boundary() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let obj = opaque(&mut vm, "Landroidx/compose/material3/TextFieldColors;").unwrap();
    let mut a = vec![obj];
    a.extend((1..=43).map(JValue::Long));
    a[11] = vm.alloc_string("selection");
    a.push(JValue::Null);
    field(&mut vm, &a).unwrap();
    for (key, index) in [
        ("Cursor", 9),
        ("selection", 11),
        ("FocusedIndicator", 12),
        ("ErrorSuffix", 43),
    ] {
        assert_eq!(get(&vm, obj, key), a[index]);
    }
    assert!(binding(FIELD, "getErrorSuffixColor-0d7_KjU", "()J").is_some());
    assert!(binding(FIELD, "getThumbColor-0d7_KjU", "()J").is_none());
}
