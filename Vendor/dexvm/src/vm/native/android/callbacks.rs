//! Guest callback scheduling. Work is delivered by the owning VM pump.
use super::{
    browser::runnable_post,
    widget_state::{read, store},
};
use crate::vm::native::*;
use JValue::{Int, Long, Null};
const FRAME: &str = "Landroid/view/Choreographer;";
const TASK: &str = "Lorg/dexvm/android/PostedCallback;";

fn frame_instance(vm: &mut Vm, _: &[JValue]) -> R {
    let class = vm.ensure_class_by_desc(FRAME).map_err(NatErr::Fatal)? as usize;
    if let Some(&v) = vm.classes[class].statics.first() {
        return Ok(v);
    }
    let v = opaque_object(vm, FRAME)?;
    vm.classes[class].statics.push(v);
    vm.classes[class].statics_lazy.push(None);
    Ok(v)
}
fn post(vm: &mut Vm, receiver: JValue, callback: JValue, frame: bool) -> R {
    if callback.is_null_ref() {
        return Err(npe(vm));
    }
    let task = opaque_object(vm, TASK)?;
    store(vm, &[task, callback], "callback")?;
    store(vm, &[task, Int(frame.into())], "frame")?;
    runnable_post(vm, &[receiver, task, Long(if frame { 16 } else { 0 })])?;
    Ok(Null)
}
fn remove_frame(vm: &mut Vm, a: &[JValue]) -> R {
    let mut calls = std::mem::take(&mut vm.deferred);
    calls.retain(|call| {
        call.receiver != a[0] || vm.instance_field(call.runnable.as_obj(), "callback") != Some(a[1])
    });
    vm.deferred = calls;
    Ok(Null)
}
fn run(vm: &mut Vm, a: &[JValue]) -> R {
    let cb = read(vm, a, "callback")?;
    if !read(vm, a, "frame")?.is_zero() {
        let time = vm
            .monotonic_origin
            .elapsed()
            .as_nanos()
            .min(i64::MAX as u128) as i64;
        return inv_virt(vm, cb, "doFrame", "(J)V", &[Long(time)]);
    }
    let target = read(vm, &[cb], "target")?;
    let result = inv_virt(
        vm,
        target,
        "dispatchMessage",
        "(Landroid/os/Message;)V",
        &[cb],
    );
    store(vm, &[cb, Int(0)], "queued")?;
    result
}
fn obtain(vm: &mut Vm, a: &[JValue]) -> R {
    let msg = opaque_object(vm, "Landroid/os/Message;")?;
    for (key, value) in ["target", "what", "obj"].iter().zip(a) {
        store(vm, &[msg, *value], key)?;
    }
    Ok(msg)
}
fn send(vm: &mut Vm, a: &[JValue]) -> R {
    let target = read(vm, a, "target")?;
    if target.is_null_ref() {
        return Err(npe(vm));
    }
    if !read(vm, a, "queued")?.is_zero() {
        return Err(iae(vm, "message already queued"));
    }
    post(vm, target, a[0], false)?;
    store(vm, &[a[0], Int(1)], "queued")
}
fn invalidate(vm: &mut Vm, a: &[JValue]) -> R {
    let callback = read(vm, a, "drawableCallback")?;
    if !callback.is_null_ref() {
        inv_virt(
            vm,
            callback,
            "invalidateDrawable",
            "(Landroid/graphics/drawable/Drawable;)V",
            &[a[0]],
        )?;
    }
    Ok(Null)
}
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
 [TASK] instance "run" "()V" => rooted_native!(run);
 [FRAME]
 static "getInstance" "()Landroid/view/Choreographer;" => frame_instance;
 instance "postFrameCallback" "(Landroid/view/Choreographer$FrameCallback;)V" => |vm,a|post(vm,a[0],a[1],true);
 instance "removeFrameCallback" "(Landroid/view/Choreographer$FrameCallback;)V" => remove_frame;
 ["Landroid/os/Message;"]
 static "obtain" ["()Landroid/os/Message;","(Landroid/os/Handler;)Landroid/os/Message;","(Landroid/os/Handler;I)Landroid/os/Message;","(Landroid/os/Handler;ILjava/lang/Object;)Landroid/os/Message;"] => obtain;
 instance "sendToTarget" "()V" => send;
 instance "getTarget" "()Landroid/os/Handler;" => |vm,a|read(vm,a,"target");
 instance "setTarget" "(Landroid/os/Handler;)V" => |vm,a|store(vm,a,"target");
 ["Landroid/os/Handler;"]
 instance "obtainMessage" ["()Landroid/os/Message;","(I)Landroid/os/Message;","(ILjava/lang/Object;)Landroid/os/Message;"] => obtain;
 instance "dispatchMessage" "(Landroid/os/Message;)V" => |vm,a|inv_virt(vm,a[0],"handleMessage","(Landroid/os/Message;)V",&a[1..]);
 instance "handleMessage" "(Landroid/os/Message;)V" => return_void;
 ["Landroid/webkit/WebView$WebViewTransport;"]
 instance "<init>" "(Landroid/webkit/WebView;)V" => |vm,a|store(vm,&[a[0],Null],"webView");
 instance "setWebView" "(Landroid/webkit/WebView;)V" => |vm,a|store(vm,a,"webView");
 instance "getWebView" "()Landroid/webkit/WebView;" => |vm,a|read(vm,a,"webView");
 ["Landroid/view/accessibility/AccessibilityNodeInfo;"]
 static "obtain" "()Landroid/view/accessibility/AccessibilityNodeInfo;" => |vm,_|opaque_object(vm,"Landroid/view/accessibility/AccessibilityNodeInfo;");
 instance "setContentDescription" "(Ljava/lang/CharSequence;)V" => |vm,a|store(vm,a,"description");
 instance "getContentDescription" "()Ljava/lang/CharSequence;" => |vm,a|read(vm,a,"description");
 instance "setStateDescription" "(Ljava/lang/CharSequence;)V" => |vm,a|store(vm,a,"stateDescription");
 instance "getStateDescription" "()Ljava/lang/CharSequence;" => |vm,a|read(vm,a,"stateDescription");
 ["Landroid/graphics/drawable/Drawable;"]
 instance "invalidateSelf" "()V" => rooted_native!(invalidate);
 instance "setCallback" "(Landroid/graphics/drawable/Drawable$Callback;)V" => |vm,a|store(vm,a,"drawableCallback");
 instance "getCallback" "()Landroid/graphics/drawable/Drawable$Callback;" => |vm,a|read(vm,a,"drawableCallback");
};

#[test]
fn frame_queue_removes_by_identity_and_keeps_other_callbacks_alive() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let owner = frame_instance(&mut vm, &[]).unwrap();
    let a = opaque_object(&mut vm, "Ljava/lang/Object;").unwrap();
    let b = opaque_object(&mut vm, "Ljava/lang/Object;").unwrap();
    for cb in [a, b, a] {
        post(&mut vm, owner, cb, true).unwrap();
    }
    remove_frame(&mut vm, &[owner, a]).unwrap();
    vm.gc(&[]);
    assert_eq!(frame_instance(&mut vm, &[]).unwrap(), owner);
    assert_eq!(vm.deferred.len(), 1);
    let task = vm.deferred[0].runnable;
    assert_eq!(read(&mut vm, &[task], "callback").unwrap(), b);
}

#[test]
fn message_delivers_once_on_pump_and_rejects_double_send() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_native(ne!(
        "Ltest/MessageTarget;",
        "handleMessage",
        "(Landroid/os/Message;)V",
        true,
        |vm, a| { store(vm, &[a[1], Int(88)], "arg1") }
    ))
    .unwrap();
    let target = opaque_object(&mut vm, "Ltest/MessageTarget;").unwrap();
    let c = vm.object_class(target).unwrap();
    vm.classes[c as usize].superclass =
        Some(vm.ensure_class_by_desc("Landroid/os/Handler;").unwrap());
    let msg = obtain(&mut vm, &[target, Int(12)]).unwrap();
    send(&mut vm, &[msg]).unwrap();
    assert!(send(&mut vm, &[msg]).is_err());
    assert_eq!(read(&mut vm, &[msg], "arg1").unwrap().as_int(), 0);
    crate::vm::browser::pump(&mut vm).unwrap();
    assert_eq!(read(&mut vm, &[msg], "arg1").unwrap(), Int(88));
    assert!(vm.deferred.is_empty());
}
