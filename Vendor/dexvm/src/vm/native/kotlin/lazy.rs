//! kotlin.Lazy and LazyKt bridges.
use crate::vm::native::*;

fn lazy(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/SynchronizedLazyImpl;",
        Native::KotlinLazy {
            f: args[0],
            value: None,
            evaluating: Vec::new(),
        },
    )
}
fn lazy_mode(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/SynchronizedLazyImpl;",
        Native::KotlinLazy {
            f: args[1],
            value: None,
            evaluating: Vec::new(),
        },
    )
}
fn get_value(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::KotlinLazy { value: Some(v), .. }) = payload(vm, args[0]) {
        return Ok(*v);
    }
    // Android's SynchronizedLazyImpl fails on same-thread recursion and blocks
    // other threads. A coroutine here can park inside its initializer, so an
    // evaluating coroutine and a fresh one may both need the value: only the
    // caller already inside this initializer is a real recursion.
    let caller = vm.job_token();
    let f = match payload(vm, args[0]) {
        Some(Native::KotlinLazy { f, evaluating, .. }) => {
            if evaluating.contains(&caller) {
                return Err(iae(vm, "Lazy value cannot be computed recursively"));
            }
            *f
        }
        _ => return Err(npe(vm)),
    };
    if f.is_null_ref() {
        return Err(npe(vm));
    }
    if let Some(Native::KotlinLazy { evaluating, .. }) = payload_mut(vm, args[0]) {
        evaluating.push(caller);
    }
    let finish = |vm: &mut Vm| {
        if let Some(Native::KotlinLazy { evaluating, .. }) = payload_mut(vm, args[0]) {
            if let Some(index) = evaluating.iter().position(|token| *token == caller) {
                evaluating.swap_remove(index);
            }
        }
    };
    match inv_virt(vm, f, "invoke", "()Ljava/lang/Object;", &[]) {
        Ok(v) => {
            finish(vm);
            if let Some(Native::KotlinLazy { value, .. }) = payload_mut(vm, args[0]) {
                *value = Some(v);
            }
            Ok(v)
        }
        Err(e) => {
            finish(vm);
            Err(e)
        }
    }
}

lazy_enum! {
    "Lkotlin/LazyThreadSafetyMode;", "alloc LazyThreadSafetyMode",
    lazy_lazy_mode_synchronized => "SYNCHRONIZED" = 0;
    lazy_lazy_mode_publication => "PUBLICATION" = 1;
    lazy_lazy_mode_none => "NONE" = 2;
}

#[cfg(feature = "kotlin")]
lazy_enum! {
    "Lkotlin/text/RegexOption;", "alloc RegexOption",
    lazy_regex_option_unix_lines => "UNIX_LINES" = 0;
    lazy_regex_option_comments => "COMMENTS" = 1;
    lazy_regex_option_ignore_case => "IGNORE_CASE" = 2;
    lazy_regex_option_multiline => "MULTILINE" = 3;
    lazy_regex_option_dot_matches_all => "DOT_MATCHES_ALL" = 4;
    lazy_regex_option_literal => "LITERAL" = 5;
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/Lazy;"]
        instance "isInitialized" "()Z" => getter!(KotlinLazy { value, .. } => JValue::Int(i32::from(value.is_some())));
        instance "getValue" "()Ljava/lang/Object;" => get_value;
    ["Lkotlin/LazyKt;"]
        static "lazy" "(Lkotlin/jvm/functions/Function0;)Lkotlin/Lazy;" => lazy;
        static "lazy" "(Lkotlin/LazyThreadSafetyMode;Lkotlin/jvm/functions/Function0;)Lkotlin/Lazy;" => lazy_mode;
};
