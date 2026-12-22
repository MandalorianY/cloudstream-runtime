//! Package-VM local channels. Only a bounded plain-text snapshot crosses the host boundary.
use super::widget_state::{read, store};
use crate::vm::native::*;
const MANAGER: &str = "Landroidx/core/app/NotificationManagerCompat;";
const NOTE: &str = "Landroid/app/Notification;";
const BUILDER: &str = "Landroidx/core/app/NotificationCompat$Builder;";
const CHANNEL: &str = "Landroid/app/NotificationChannel;";

#[test]
fn notification_snapshots_and_requires_current_host_consent() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let service = vm.alloc_string("notification");
    let manager =
        super::context::context_system_service(&mut vm, &[JValue::Null, service]).unwrap();
    assert!(!manager.is_null_ref());
    let channel = opaque_object(&mut vm, CHANNEL).unwrap();
    let id = vm.alloc_string("messages");
    vm.invoke_virtual_args(
        channel,
        "<init>",
        "(Ljava/lang/String;Ljava/lang/CharSequence;I)V",
        vec![id, id, JValue::Int(3)],
    )
    .unwrap();
    vm.invoke_virtual_args(
        manager,
        "createNotificationChannel",
        "(Landroid/app/NotificationChannel;)V",
        vec![channel],
    )
    .unwrap();
    let ctx = super::application_context(&mut vm, &[]).unwrap();
    let builder = opaque_object(&mut vm, BUILDER).unwrap();
    vm.invoke_virtual_args(
        builder,
        "<init>",
        "(Landroid/content/Context;Ljava/lang/String;)V",
        vec![ctx, id],
    )
    .unwrap();
    let title = vm.alloc_string("test");
    let sig = "(Ljava/lang/CharSequence;)Landroidx/core/app/NotificationCompat$Builder;";
    vm.invoke_virtual_args(builder, "setContentTitle", sig, vec![title])
        .unwrap();
    let note = vm
        .invoke_virtual(builder, "build", "()Landroid/app/Notification;")
        .unwrap();
    vm.invoke_virtual_args(builder, "setContentTitle", sig, vec![id])
        .unwrap();
    let compat = vm
        .invoke_static(
            MANAGER,
            "from",
            "(Landroid/content/Context;)Landroidx/core/app/NotificationManagerCompat;",
            vec![ctx],
        )
        .unwrap();
    let send = |vm: &mut Vm| {
        vm.invoke_virtual_args(
            compat,
            "notify",
            "(ILandroid/app/Notification;)V",
            vec![JValue::Int(42), note],
        )
    };
    vm.environment = Some(std::sync::Arc::new(|_| {
        Ok(serde_json::json!({"accepted":false}))
    }));
    assert!(send(&mut vm).is_err());
    vm.environment = Some(std::sync::Arc::new(|e| {
        assert_eq!(
            e["command"],
            serde_json::json!({"op":"localNotification","channel":"messages","id":42,"title":"test","body":"","sound":false})
        );
        Ok(serde_json::json!({"accepted":true}))
    }));
    send(&mut vm).unwrap();
}

fn channel(vm: &mut Vm, a: &[JValue]) -> R {
    let id = jstr(vm, a[1])?;
    if id.is_empty() || id.chars().count() > 128 || !(0..=5).contains(&a[3].as_int()) {
        return Err(iae(vm, "invalid channel"));
    }
    store(vm, a, "channel")?;
    store(vm, &[a[0], a[2]], "name")?;
    store(vm, &[a[0], a[3]], "importance")
}
fn channels(vm: &mut Vm) -> R {
    let owner = super::application_context(vm, &[])?;
    let existing = read(vm, &[owner], "channels")?;
    if !existing.is_null_ref() {
        return Ok(existing);
    }
    let map = alloc(vm, "Ljava/util/HashMap;", Native::Map(Vec::new()))?;
    store(vm, &[owner, map], "channels")?;
    Ok(map)
}
fn register(vm: &mut Vm, a: &[JValue]) -> R {
    let map = channels(vm)?;
    let key = read(vm, &a[1..], "channel")?;
    inv_virt(
        vm,
        map,
        "put",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[key, a[1]],
    )?;
    Ok(JValue::Null)
}
fn set(vm: &mut Vm, a: &[JValue], name: &str) -> R {
    store(vm, a, name)?;
    Ok(a[0])
}
fn build(vm: &mut Vm, a: &[JValue]) -> R {
    let note = alloc(vm, NOTE, Native::Opaque)?;
    vm.retain_native_values(&[note]);
    for key in [
        "channel",
        "sound",
        "icon",
        "priority",
        "autoCancel",
        "title",
        "body",
    ] {
        let mut value = read(vm, a, key)?;
        if key == "body" {
            let style = read(vm, a, "style")?;
            if !style.is_null_ref() {
                let big = read(vm, &[style], "bigText")?;
                if !big.is_null_ref() {
                    value = big;
                }
            }
        }
        if matches!(key, "title" | "body") && !value.is_null_ref() && peek_str(vm, value).is_none()
        {
            value = inv_virt(vm, value, "toString", "()Ljava/lang/String;", &[])?;
        }
        store(vm, &[note, value], key)?;
    }
    Ok(note)
}
fn notify(vm: &mut Vm, a: &[JValue]) -> R {
    let note = &a[2..];
    let map = channels(vm)?;
    let key = read(vm, note, "channel")?;
    let channel = inv_virt(
        vm,
        map,
        "get",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        &[key],
    )?;
    if channel.is_null_ref() {
        return Err(iae(vm, "unregistered notification channel"));
    }
    let importance = read(vm, &[channel], "importance")?.as_int();
    let sound = importance >= 3 && !read(vm, &[channel], "sound")?.is_null_ref();
    let text = |vm: &mut Vm, key: &str, max: usize| -> Result<String, NatErr> {
        let v = read(vm, note, key)?;
        Ok(peek_str(vm, v)
            .unwrap_or_default()
            .chars()
            .take(max)
            .collect())
    };
    let denied = |vm: &mut Vm| {
        NatErr::Throw(vm.throwable_of(
            "Ljava/lang/SecurityException;",
            "notification not permitted",
        ))
    };
    if importance == 0 || vm.environment.is_none() {
        return Err(denied(vm));
    }
    let request = serde_json::json!({"op":"localNotification","id":a[1].as_int(),"channel":jstr(vm,key)?,"title":text(vm,"title",160)?,"body":text(vm,"body",1024)?,"sound":sound});
    let result = crate::vm::browser::request(vm, request)?;
    if result["accepted"].as_bool() != Some(true) {
        return Err(denied(vm));
    }
    Ok(JValue::Null)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [CHANNEL]
        instance "<init>" "(Ljava/lang/String;Ljava/lang/CharSequence;I)V" => channel;
        instance "setDescription" "(Ljava/lang/String;)V" => |vm,a| store(vm,a,"description");
        instance "setSound" "(Landroid/net/Uri;Landroid/media/AudioAttributes;)V" => |vm,a| {
            store(vm,a,"sound")?;
            store(vm,&[a[0],a[2]],"attributes")
        };
    ["Landroid/app/NotificationManager;"]
        instance "createNotificationChannel" "(Landroid/app/NotificationChannel;)V" => rooted_native!(register);
    ["Landroidx/core/app/NotificationCompat$BigTextStyle;"]
        instance "<init>" "()V" => |vm,a| store(vm,&[a[0],JValue::Null],"bigText");
        instance "bigText" "(Ljava/lang/CharSequence;)Landroidx/core/app/NotificationCompat$BigTextStyle;" => |vm,a| set(vm,a,"bigText");
    [BUILDER]
        instance "<init>" "(Landroid/content/Context;Ljava/lang/String;)V" => |vm,a| store(vm,&[a[0],a[2]],"channel");
        instance "setContentTitle" "(Ljava/lang/CharSequence;)Landroidx/core/app/NotificationCompat$Builder;" => |vm,a| set(vm,a,"title");
        instance "setContentText" "(Ljava/lang/CharSequence;)Landroidx/core/app/NotificationCompat$Builder;" => |vm,a| set(vm,a,"body");
        instance "setStyle" "(Landroidx/core/app/NotificationCompat$Style;)Landroidx/core/app/NotificationCompat$Builder;" => |vm,a| set(vm,a,"style");
        instance "setAutoCancel" "(Z)Landroidx/core/app/NotificationCompat$Builder;" => |vm,a| set(vm,a,"autoCancel");
        instance "setPriority" "(I)Landroidx/core/app/NotificationCompat$Builder;" => |vm,a| set(vm,a,"priority");
        instance "setSmallIcon" "(I)Landroidx/core/app/NotificationCompat$Builder;" => |vm,a| set(vm,a,"icon");
        instance "setSound" "(Landroid/net/Uri;)Landroidx/core/app/NotificationCompat$Builder;" => |vm,a| set(vm,a,"sound");
        instance "build" "()Landroid/app/Notification;" => rooted_native!(build);
    [MANAGER]
        static "from" "(Landroid/content/Context;)Landroidx/core/app/NotificationManagerCompat;" => |vm,_| opaque_object(vm,MANAGER);
        instance "notify" "(ILandroid/app/Notification;)V" => rooted_native!(notify);
};
