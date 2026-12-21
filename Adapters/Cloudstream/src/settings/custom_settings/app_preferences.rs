//! Cloudstream's device preferences use the same scoped default store as
//! AndroidX settings. Handles cache identity, never values.
use super::*;

const FACTORY: &str = "Lcom/lagradost/cloudstream4/DevicePreferenceStore_androidKt;";
const APP: &str = "Lcom/lagradost/cloudstream4/AppSettings;";
const UI: &str = "Lcom/lagradost/cloudstream4/UIPreferences;";
const DATA: &str = "Lcom/mihon/common/preference/PreferenceData;";
const QUALITY: &str = "Lcom/lagradost/cloudstream3/SearchQuality;";

fn app(vm: &mut Vm, a: &[JValue]) -> R {
    let store = vm
        .invoke_static(
            "Landroidx/preference/PreferenceManager;",
            "getDefaultSharedPreferences",
            "(Landroid/content/Context;)Landroid/content/SharedPreferences;",
            vec![a[0]],
        )
        .map_err(NatErr::Fatal)?;
    let ui = allocate(vm, UI)?;
    set(vm, ui, "store", store);
    let result = allocate(vm, APP)?;
    set(vm, result, "ui", ui);
    Ok(result)
}
#[derive(Clone, Copy)]
enum DefaultValue {
    Bool(bool),
    Int(i32),
    Text(&'static str),
    Qualities,
}
fn field(vm: &mut Vm, ui: JValue, key: &str, default: DefaultValue) -> R {
    let cached = get(vm, ui, key);
    if !cached.is_null_ref() {
        return Ok(cached);
    }
    let data = allocate(vm, DATA)?;
    let store = get(vm, ui, "store");
    set(vm, data, "store", store);
    string(vm, data, "key", key);
    let (kind, value) = match default {
        DefaultValue::Bool(b) => (0, JValue::Int(i32::from(b))),
        DefaultValue::Int(n) => (1, JValue::Int(n)),
        DefaultValue::Text(s) => (2, vm.alloc_string(s)),
        DefaultValue::Qualities => (3, JValue::Null),
    };
    set(vm, data, "type", JValue::Int(kind));
    set(vm, data, "default", value);
    set(vm, ui, key, data);
    Ok(data)
}
fn boxed(vm: &mut Vm, kind: i32, value: JValue) -> R {
    match kind {
        0 => vm
            .invoke_static(
                "Ljava/lang/Boolean;",
                "valueOf",
                "(Z)Ljava/lang/Boolean;",
                vec![value],
            )
            .map_err(NatErr::Fatal),
        1 => vm
            .invoke_static(
                "Ljava/lang/Integer;",
                "valueOf",
                "(I)Ljava/lang/Integer;",
                vec![value],
            )
            .map_err(NatErr::Fatal),
        2 => Ok(value),
        _ => quality_set(vm, value, false),
    }
}
fn quality_set(vm: &mut Vm, value: JValue, serialize: bool) -> R {
    let mut result = Vec::new();
    if !value.is_null_ref() {
        let all = vm
            .invoke_static(
                QUALITY,
                "values",
                "()[Lcom/lagradost/cloudstream3/SearchQuality;",
                vec![],
            )
            .map_err(NatErr::Fatal)?;
        for quality in list(vm, all) {
            let name = invoke(vm, quality, "name", "()Ljava/lang/String;", vec![])?;
            let key = if serialize { quality } else { name };
            if invoke(vm, value, "contains", "(Ljava/lang/Object;)Z", vec![key])?.as_int() != 0 {
                result.push(if serialize { name } else { quality });
            }
        }
    }
    vm.alloc_native("Ljava/util/HashSet;", Native::Set(result))
        .map_err(NatErr::Fatal)
}
fn read(vm: &mut Vm, a: &[JValue]) -> R {
    let kind = get(vm, a[0], "type").as_int();
    let (name, sig) = match kind {
        0 => ("getBoolean", "(Ljava/lang/String;Z)Z"),
        1 => ("getInt", "(Ljava/lang/String;I)I"),
        2 => (
            "getString",
            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        ),
        _ => (
            "getStringSet",
            "(Ljava/lang/String;Ljava/util/Set;)Ljava/util/Set;",
        ),
    };
    let value = invoke(
        vm,
        get(vm, a[0], "store"),
        name,
        sig,
        vec![get(vm, a[0], "key"), get(vm, a[0], "default")],
    )?;
    boxed(vm, kind, value)
}
fn write(vm: &mut Vm, a: &[JValue]) -> R {
    let key = get(vm, a[0], "key");
    let (name, sig, args) = if a.len() == 1 {
        (
            "remove",
            "(Ljava/lang/String;)Landroid/content/SharedPreferences$Editor;",
            vec![key],
        )
    } else {
        if a[1].is_null_ref() {
            return Err(failure(vm, "null device preference"));
        }
        let (name, sig, value) = match get(vm, a[0], "type").as_int() {
            0 => (
                "putBoolean",
                "(Ljava/lang/String;Z)Landroid/content/SharedPreferences$Editor;",
                invoke(vm, a[1], "booleanValue", "()Z", vec![])?,
            ),
            1 => (
                "putInt",
                "(Ljava/lang/String;I)Landroid/content/SharedPreferences$Editor;",
                invoke(vm, a[1], "intValue", "()I", vec![])?,
            ),
            2 => (
                "putString",
                "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/SharedPreferences$Editor;",
                a[1],
            ),
            _ => (
                "putStringSet",
                "(Ljava/lang/String;Ljava/util/Set;)Landroid/content/SharedPreferences$Editor;",
                quality_set(vm, a[1], true)?,
            ),
        };
        (name, sig, vec![key, value])
    };
    let editor = invoke(
        vm,
        get(vm, a[0], "store"),
        "edit",
        "()Landroid/content/SharedPreferences$Editor;",
        vec![],
    )?;
    invoke(vm, editor, name, sig, args)?;
    invoke(vm, editor, "apply", "()V", vec![])
}
pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    register(
        vm,
        FACTORY,
        "AppSettings",
        "(Landroid/content/Context;)Lcom/lagradost/cloudstream4/AppSettings;",
        false,
        app,
    )?;
    register(
        vm,
        APP,
        "getUi",
        "()Lcom/lagradost/cloudstream4/UIPreferences;",
        true,
        |vm, a| Ok(get(vm, a[0], "ui")),
    )?;
    for (name, sig, f) in [
        (
            "get",
            "()Ljava/lang/Object;",
            read as fn(&mut Vm, &[JValue]) -> R,
        ),
        ("set", "(Ljava/lang/Object;)V", write),
        ("delete", "()V", write),
        ("isSet", "()Z", |vm, a| {
            invoke(
                vm,
                get(vm, a[0], "store"),
                "contains",
                "(Ljava/lang/String;)Z",
                vec![get(vm, a[0], "key")],
            )
        }),
        ("key", "()Ljava/lang/String;", |vm, a| {
            Ok(get(vm, a[0], "key"))
        }),
        ("defaultValue", "()Ljava/lang/Object;", |vm, a| {
            boxed(vm, get(vm, a[0], "type").as_int(), get(vm, a[0], "default"))
        }),
    ] {
        register(vm, DATA, name, sig, true, f)?;
    }
    use DefaultValue::*;
    macro_rules! fields {($(($getter:literal,$key:literal,$default:expr)),* $(,)?)=>{
        $(register(vm,UI,$getter,"()Lcom/mihon/common/preference/PreferenceData;",true,|vm,a|field(vm,a[0],$key,$default))?;)*
    }}
    fields!(
        ("getPrimaryColor", "primary_color_key", Text("Normal")),
        ("getTheme", "app_theme_key", Text("AmoledLight")),
        ("getLayout", "app_layout_key", Int(-1)),
        ("getBottomTitle", "bottom_title_key", Bool(true)),
        ("getAdvancedSearch", "advanced_search", Bool(true)),
        (
            "getSearchSuggestions",
            "search_suggestions_enabled",
            Bool(true)
        ),
        (
            "getKitsuPostersEnabled",
            "show_kitsu_posters_key",
            Bool(true)
        ),
        ("getTrailersEnabled", "show_trailers_key", Bool(true)),
        ("getCastEnabled", "show_cast_in_details_key", Bool(true)),
        ("getFillersEnabled", "show_fillers_key", Bool(false)),
        (
            "getShowMetadataOverlay",
            "show_player_metadata_key",
            Bool(true)
        ),
        ("getOverscanDp", "overscan_key", Int(0)),
        ("getPosterSize", "poster_size_key", Int(0)),
        ("getPosterShowHd", "show_hd_key", Bool(true)),
        ("getPosterShowDub", "show_dub_key", Bool(true)),
        ("getPosterShowSub", "show_sub_key", Bool(true)),
        ("getPosterShowRating", "show_rating_key", Bool(true)),
        ("getPosterShowTitle", "show_title_key", Bool(true)),
        ("getPosterShowEpisode", "show_episode_text_key", Bool(true)),
        ("getShowClock", "tv_layout_clock_key", Bool(false)),
        ("getRandomButtonEnabled", "random_button_key", Bool(false)),
        ("getConfirmExit", "confirm_exit_key", Int(-1)),
        (
            "getFilterQuality",
            "pref_filter_search_quality_key2",
            Qualities
        ),
    );
    Ok(())
}

#[test]
fn cloudstream_ui_handles_share_stored_values_without_sharing_vms() {
    const PACKAGE: &[u8] = include_bytes!("../../../../../Tests/Fixtures/custom-settings.cs3");
    let open = |vm: &mut Vm| {
        let ctx = allocate(vm, "Landroidx/appcompat/app/AppCompatActivity;").unwrap();
        let app = vm
            .invoke_static(
                FACTORY,
                "AppSettings",
                "(Landroid/content/Context;)Lcom/lagradost/cloudstream4/AppSettings;",
                vec![ctx],
            )
            .unwrap();
        invoke(
            vm,
            app,
            "getUi",
            "()Lcom/lagradost/cloudstream4/UIPreferences;",
            vec![],
        )
        .unwrap()
    };
    let pref = |vm: &mut Vm, ui, name: &str| {
        invoke(
            vm,
            ui,
            name,
            "()Lcom/mihon/common/preference/PreferenceData;",
            vec![],
        )
        .unwrap()
    };
    let mut previous = None;
    for setup in [super::install_prompt_styles, super::install] {
        let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
        let vm = runtime.context.vm();
        setup(vm).unwrap();
        let ui = open(vm);
        let layout = pref(vm, ui, "getLayout");
        let value = |vm: &mut Vm, h| invoke(vm, h, "get", "()Ljava/lang/Object;", vec![]).unwrap();
        let int = |vm: &mut Vm, h| {
            let v = value(vm, h);
            invoke(vm, v, "intValue", "()I", vec![]).unwrap().as_int()
        };
        assert_eq!(int(vm, layout), -1);
        let title = pref(vm, ui, "getPosterShowTitle");
        let theme = pref(vm, ui, "getTheme");
        let filter = pref(vm, ui, "getFilterQuality");
        if let Some(snapshot) = previous.take() {
            vm.shared_preferences = snapshot;
            assert_eq!(int(vm, layout), 2);
            let restored = value(vm, title);
            assert_eq!(
                invoke(vm, restored, "booleanValue", "()Z", vec![]).unwrap(),
                JValue::Int(0)
            );
            let restored = value(vm, theme);
            assert_eq!(text(vm, restored), "Dark");
            let restored = value(vm, filter);
            assert_eq!(
                invoke(vm, restored, "size", "()I", vec![]).unwrap(),
                JValue::Int(1)
            );
            invoke(vm, layout, "delete", "()V", vec![]).unwrap();
            assert_eq!(int(vm, layout), -1);
            assert_eq!(
                invoke(vm, layout, "isSet", "()Z", vec![]).unwrap(),
                JValue::Int(0)
            );
        } else {
            let all = vm
                .invoke_static(
                    QUALITY,
                    "values",
                    "()[Lcom/lagradost/cloudstream3/SearchQuality;",
                    vec![],
                )
                .unwrap();
            let q = list(vm, all)[0];
            let selected = vm
                .alloc_native("Ljava/util/HashSet;", Native::Set(vec![q]))
                .unwrap();
            for (handle, v) in [
                (layout, boxed(vm, 1, JValue::Int(2)).unwrap()),
                (title, boxed(vm, 0, JValue::Int(0)).unwrap()),
                (theme, vm.alloc_string("Dark")),
                (filter, selected),
            ] {
                invoke(vm, handle, "set", "(Ljava/lang/Object;)V", vec![v]).unwrap();
            }
            let peer = open(vm);
            let second = pref(vm, peer, "getLayout");
            assert_eq!(int(vm, second), 2);
            previous = Some(vm.shared_preferences.clone());
        }
    }
}
