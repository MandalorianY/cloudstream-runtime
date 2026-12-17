//! Minimal RxJava 1 bridge. The VM is single-threaded, so streams are
//! evaluated synchronously while preserving values and terminal errors.

use super::*;
use crate::vm::object::RxOperator;

type RxPayload = (Vec<JValue>, JValue, JValue, Vec<RxOperator>);

fn rx_alloc(vm: &mut Vm, class: &str, payload: RxPayload) -> R {
    let (values, error, callable, operators) = payload;
    alloc(
        vm,
        class,
        Native::RxObservable {
            values,
            error,
            callable,
            operators,
        },
    )
}

fn observable_values(vm: &mut Vm, values: Vec<JValue>) -> R {
    rx_alloc(
        vm,
        "Lrx/Observable;",
        (values, JValue::Null, JValue::Null, Vec::new()),
    )
}

pub(crate) fn rx_just_value(vm: &mut Vm, value: JValue) -> R {
    observable_values(vm, vec![value])
}

pub(crate) fn rx_error_value(vm: &mut Vm, error: JValue) -> R {
    rx_alloc(
        vm,
        "Lrx/Observable;",
        (Vec::new(), error, JValue::Null, Vec::new()),
    )
}

fn rx_payload(vm: &mut Vm, value: JValue) -> Result<RxPayload, NatErr> {
    match payload(vm, value) {
        Some(Native::RxObservable {
            values,
            error,
            callable,
            operators,
        }) => Ok((values.clone(), *error, *callable, operators.clone())),
        _ => Err(npe(vm)),
    }
}

fn rx_materialize(vm: &mut Vm, value: JValue) -> Result<(Vec<JValue>, JValue), NatErr> {
    let (mut values, mut error, callable, operators) = rx_payload(vm, value)?;
    if !callable.is_null() {
        match inv_virt(vm, callable, "call", "()Ljava/lang/Object;", &[]) {
            Ok(value) => values.push(value),
            Err(NatErr::Throw(thrown)) => error = JValue::Obj(thrown),
            Err(other) => return Err(other),
        }
    }

    for operator in operators {
        match operator {
            RxOperator::OnErrorReturn(callback) => {
                if !error.is_null() {
                    match inv_virt(
                        vm,
                        callback,
                        "call",
                        "(Ljava/lang/Object;)Ljava/lang/Object;",
                        &[error],
                    ) {
                        Ok(value) => {
                            values = vec![value];
                            error = JValue::Null;
                        }
                        Err(NatErr::Throw(thrown)) => error = JValue::Obj(thrown),
                        Err(other) => return Err(other),
                    }
                }
            }
            RxOperator::OnErrorResumeNext(callback) => {
                if !error.is_null() {
                    match inv_virt(
                        vm,
                        callback,
                        "call",
                        "(Ljava/lang/Object;)Ljava/lang/Object;",
                        &[error],
                    ) {
                        Ok(nested) => {
                            let (nested_values, nested_error) = rx_materialize(vm, nested)?;
                            values = nested_values;
                            error = nested_error;
                        }
                        Err(NatErr::Throw(thrown)) => error = JValue::Obj(thrown),
                        Err(other) => return Err(other),
                    }
                }
            }
            RxOperator::DoOnTerminate(callback) => {
                match inv_virt(vm, callback, "run", "()V", &[]) {
                    Ok(_) => {}
                    Err(NatErr::Throw(thrown)) => error = JValue::Obj(thrown),
                    Err(other) => return Err(other),
                }
            }
            _ => {
                if !error.is_null() {
                    break;
                }
                match operator {
                    RxOperator::Map(callback) => {
                        let mut mapped = Vec::with_capacity(values.len());
                        for value in values {
                            match inv_virt(
                                vm,
                                callback,
                                "call",
                                "(Ljava/lang/Object;)Ljava/lang/Object;",
                                &[value],
                            ) {
                                Ok(value) => mapped.push(value),
                                Err(NatErr::Throw(thrown)) => {
                                    error = JValue::Obj(thrown);
                                    break;
                                }
                                Err(other) => return Err(other),
                            }
                        }
                        values = mapped;
                    }
                    RxOperator::FlatMap(callback) => {
                        let mut flattened = Vec::new();
                        for value in values {
                            let nested = match inv_virt(
                                vm,
                                callback,
                                "call",
                                "(Ljava/lang/Object;)Ljava/lang/Object;",
                                &[value],
                            ) {
                                Ok(nested) => nested,
                                Err(NatErr::Throw(thrown)) => {
                                    error = JValue::Obj(thrown);
                                    break;
                                }
                                Err(other) => return Err(other),
                            };
                            let (nested_values, nested_error) = rx_materialize(vm, nested)?;
                            if !nested_error.is_null() {
                                error = nested_error;
                                break;
                            }
                            flattened.extend(nested_values);
                        }
                        values = flattened;
                    }
                    RxOperator::DoOnNext(callback) => {
                        for value in &values {
                            match inv_virt(vm, callback, "call", "(Ljava/lang/Object;)V", &[*value])
                            {
                                Ok(_) => {}
                                Err(NatErr::Throw(thrown)) => {
                                    error = JValue::Obj(thrown);
                                    break;
                                }
                                Err(other) => return Err(other),
                            }
                        }
                    }
                    RxOperator::ToList => {
                        values = vec![list_alloc(vm, values)?];
                    }
                    RxOperator::OnErrorReturn(_)
                    | RxOperator::OnErrorResumeNext(_)
                    | RxOperator::DoOnTerminate(_) => unreachable!("handled above"),
                }
            }
        }
    }
    Ok((values, error))
}

fn rx_with_operator(vm: &mut Vm, value: JValue, operator: RxOperator) -> R {
    let (values, error, callable, mut operators) = rx_payload(vm, value)?;
    operators.push(operator);
    rx_alloc(vm, "Lrx/Observable;", (values, error, callable, operators))
}

fn observable_just(vm: &mut Vm, args: &[JValue]) -> R {
    rx_just_value(vm, args[0])
}

fn observable_from_callable(vm: &mut Vm, args: &[JValue]) -> R {
    rx_alloc(
        vm,
        "Lrx/Observable;",
        (Vec::new(), JValue::Null, args[0], Vec::new()),
    )
}

fn observable_flat_map(vm: &mut Vm, args: &[JValue]) -> R {
    rx_with_operator(vm, args[0], RxOperator::FlatMap(args[1]))
}

fn observable_to_blocking(vm: &mut Vm, args: &[JValue]) -> R {
    let payload = rx_payload(vm, args[0])?;
    rx_alloc(vm, "Lrx/observables/BlockingObservable;", payload)
}

fn blocking_first(vm: &mut Vm, args: &[JValue]) -> R {
    let (values, error) = rx_materialize(vm, args[0])?;
    if let JValue::Obj(error) = error {
        return Err(NatErr::Throw(error));
    }
    values.into_iter().next().ok_or_else(|| no_such_elem(vm))
}

fn rx_terminal_err(error: JValue) -> Option<NatErr> {
    if let JValue::Obj(thrown) = error {
        Some(NatErr::Throw(thrown))
    } else {
        None
    }
}

fn observable_subscribe(vm: &mut Vm, args: &[JValue]) -> R {
    let (values, error) = rx_materialize(vm, args[0])?;
    if let Some(err) = rx_terminal_err(error) {
        inv_virt(
            vm,
            args[2],
            "call",
            "(Ljava/lang/Object;)V",
            &[JValue::Null],
        )
        .map_err(|_| err)?;
        return opaque_object(vm, "Lrx/Subscription;");
    }
    for value in values {
        inv_virt(vm, args[1], "call", "(Ljava/lang/Object;)V", &[value])?;
    }
    opaque_object(vm, "Lrx/Subscription;")
}

fn blocking_subscribe(vm: &mut Vm, args: &[JValue]) -> R {
    let (values, error) = rx_materialize(vm, args[0])?;
    if let Some(err) = rx_terminal_err(error) {
        inv_virt(
            vm,
            args[2],
            "call",
            "(Ljava/lang/Object;)V",
            &[JValue::Null],
        )
        .map_err(|_| err)?;
        return Ok(JValue::Null);
    }
    for value in values {
        inv_virt(vm, args[1], "call", "(Ljava/lang/Object;)V", &[value])?;
    }
    Ok(JValue::Null)
}

fn observable_zip2(vm: &mut Vm, args: &[JValue]) -> R {
    let (a_values, a_error) = rx_materialize(vm, args[0])?;
    let (b_values, b_error) = rx_materialize(vm, args[1])?;
    if let Some(err) = rx_terminal_err(a_error) {
        return Err(err);
    }
    if let Some(err) = rx_terminal_err(b_error) {
        return Err(err);
    }
    let len = a_values.len().min(b_values.len());
    let mut values = Vec::with_capacity(len);
    for i in 0..len {
        match inv_virt(
            vm,
            args[2],
            "call",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            &[a_values[i], b_values[i]],
        ) {
            Ok(value) => values.push(value),
            Err(NatErr::Throw(thrown)) => return rx_error_value(vm, JValue::Obj(thrown)),
            Err(other) => return Err(other),
        }
    }
    observable_values(vm, values)
}

fn observable_zip_n(vm: &mut Vm, args: &[JValue]) -> R {
    let observables = coll_elems(vm, args[0])?;
    let mut streams: Vec<Vec<JValue>> = Vec::with_capacity(observables.len());
    for observable in observables {
        let (values, error) = rx_materialize(vm, observable)?;
        if let Some(err) = rx_terminal_err(error) {
            return Err(err);
        }
        streams.push(values);
    }
    let len = streams.iter().map(Vec::len).min().unwrap_or(0);
    let mut values = Vec::with_capacity(len);
    for i in 0..len {
        let row: Vec<JValue> = streams.iter().map(|s| s[i]).collect();
        let row = object_array(vm, "Ljava/lang/Object;", row)?;
        match inv_virt(
            vm,
            args[1],
            "call",
            "([Ljava/lang/Object;)Ljava/lang/Object;",
            &[row],
        ) {
            Ok(value) => values.push(value),
            Err(NatErr::Throw(thrown)) => return rx_error_value(vm, JValue::Obj(thrown)),
            Err(other) => return Err(other),
        }
    }
    observable_values(vm, values)
}

fn observable_combine_latest(vm: &mut Vm, args: &[JValue]) -> R {
    let (a_values, a_error) = rx_materialize(vm, args[0])?;
    let (b_values, b_error) = rx_materialize(vm, args[1])?;
    if let Some(err) = rx_terminal_err(a_error) {
        return Err(err);
    }
    if let Some(err) = rx_terminal_err(b_error) {
        return Err(err);
    }
    let (Some(a_last), Some(b_last)) = (a_values.last().copied(), b_values.last().copied()) else {
        return rx_just_value(vm, JValue::Null);
    };
    match inv_virt(
        vm,
        args[2],
        "call",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[a_last, b_last],
    ) {
        Ok(value) => rx_just_value(vm, value),
        Err(NatErr::Throw(thrown)) => rx_error_value(vm, JValue::Obj(thrown)),
        Err(other) => Err(other),
    }
}

fn observable_concat(vm: &mut Vm, args: &[JValue]) -> R {
    let observables = coll_elems(vm, args[0])?;
    let mut values = Vec::new();
    for observable in observables {
        let (nested_values, error) = rx_materialize(vm, observable)?;
        if let Some(err) = rx_terminal_err(error) {
            return Err(err);
        }
        values.extend(nested_values);
    }
    observable_values(vm, values)
}

fn single_from_callable(vm: &mut Vm, args: &[JValue]) -> R {
    rx_alloc(
        vm,
        "Lrx/Single;",
        (Vec::new(), JValue::Null, args[0], Vec::new()),
    )
}

fn single_subscribe(vm: &mut Vm, args: &[JValue]) -> R {
    let (_values, error) = rx_materialize(vm, args[0])?;
    if let Some(err) = rx_terminal_err(error) {
        return Err(err);
    }
    opaque_object(vm, "Lrx/Subscription;")
}

pub(crate) const RX_TABLE: &[NativeEntry] = binding_table! {
    ["Lrx/Observable;"]
        static "just" "(Ljava/lang/Object;)Lrx/Observable;" => observable_just;
        static "error" "(Ljava/lang/Throwable;)Lrx/Observable;" => |vm, args| rx_error_value(vm, args[0]);
        static "from" "(Ljava/lang/Iterable;)Lrx/Observable;" => |vm, args| {
            let values = coll_elems(vm, args[0])?;
            observable_values(vm, values)
        };
        static "fromCallable" "(Ljava/util/concurrent/Callable;)Lrx/Observable;" => observable_from_callable;
        instance "map" "(Lrx/functions/Func1;)Lrx/Observable;" => |vm, args| rx_with_operator(vm, args[0], RxOperator::Map(args[1]));
        instance "flatMap" "(Lrx/functions/Func1;)Lrx/Observable;" => observable_flat_map;
        instance "switchMap" "(Lrx/functions/Func1;)Lrx/Observable;" => observable_flat_map;
        instance "doOnNext" "(Lrx/functions/Action1;)Lrx/Observable;" => |vm, args| rx_with_operator(vm, args[0], RxOperator::DoOnNext(args[1]));
        instance "subscribeOn" "(Lrx/Scheduler;)Lrx/Observable;" => return_first;
        instance "observeOn" "(Lrx/Scheduler;)Lrx/Observable;" => return_first;
        instance "cache" "()Lrx/Observable;" => return_first;
        instance "toBlocking" "()Lrx/observables/BlockingObservable;" => observable_to_blocking;
        instance "toList" "()Lrx/Observable;" => |vm, args| rx_with_operator(vm, args[0], RxOperator::ToList);
    ["Lrx/observables/BlockingObservable;"] instance "first" "()Ljava/lang/Object;" => blocking_first;
    ["Lrx/schedulers/Schedulers;"] static "io" "()Lrx/Scheduler;" => |vm, _| opaque_object(vm, "Lrx/Scheduler;");
    ["Lrx/Subscription;"]
        instance "unsubscribe" "()V" => return_void;
        instance "isUnsubscribed" "()Z" => return_int::<0>;
    ["Lrx/Observable;"] instance "subscribe" "(Lrx/functions/Action1;Lrx/functions/Action1;)Lrx/Subscription;" => observable_subscribe;
    ["Lrx/observables/BlockingObservable;"] instance "subscribe" "(Lrx/functions/Action1;Lrx/functions/Action1;)V" => blocking_subscribe;
    ["Lrx/Observable;"]
        static "zip" "(Lrx/Observable;Lrx/Observable;Lrx/functions/Func2;)Lrx/Observable;" => observable_zip2;
        static "zip" "(Ljava/lang/Iterable;Lrx/functions/FuncN;)Lrx/Observable;" => observable_zip_n;
        static "combineLatest" "(Lrx/Observable;Lrx/Observable;Lrx/functions/Func2;)Lrx/Observable;" => observable_combine_latest;
        static "concat" "(Ljava/lang/Iterable;)Lrx/Observable;" => observable_concat;
        instance "onErrorReturn" "(Lrx/functions/Func1;)Lrx/Observable;" =>
            |vm, args| rx_with_operator(vm, args[0], RxOperator::OnErrorReturn(args[1]));
        instance "onErrorResumeNext" "(Lrx/functions/Func1;)Lrx/Observable;" =>
            |vm, args| rx_with_operator(vm, args[0], RxOperator::OnErrorResumeNext(args[1]));
        instance "doOnTerminate" "(Lrx/functions/Action0;)Lrx/Observable;" =>
            |vm, args| rx_with_operator(vm, args[0], RxOperator::DoOnTerminate(args[1]));
        instance "flatMap" "(Lrx/functions/Func1;I)Lrx/Observable;" => observable_flat_map;
    ["Lrx/Single;"]
        static "fromCallable" "(Ljava/util/concurrent/Callable;)Lrx/Single;" => single_from_callable;
        instance "observeOn" "(Lrx/Scheduler;)Lrx/Single;" => return_first;
        instance "subscribeOn" "(Lrx/Scheduler;)Lrx/Single;" => return_first;
        instance "subscribe" "()Lrx/Subscription;" => single_subscribe;
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Context, SandboxOptions};

    #[test]
    fn just_and_blocking_first_roundtrip() {
        let data = crate::test_fixture();
        let mut context = Context::new_with(&data, SandboxOptions::allow_all()).unwrap();
        let vm = context.vm();
        let observable = observable_just(vm, &[JValue::Int(42)]).unwrap();
        let blocking = observable_to_blocking(vm, &[observable]).unwrap();
        assert_eq!(blocking_first(vm, &[blocking]).unwrap(), JValue::Int(42));
    }
}
