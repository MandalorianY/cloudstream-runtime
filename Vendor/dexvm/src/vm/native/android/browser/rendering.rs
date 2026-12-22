//! Draw only host-authorized renderer pixels. The caller cannot select a window or screen.
use super::*;
use serde_json::Value;

pub(in super::super) fn draw_page(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm,a[1]=>Native::Canvas{..});
    let id = session(vm, a[0])?;
    let reply = request(vm, json!({"op":"pagePixels","session":id}))?;
    let dimension = |k: &str| {
        reply[k]
            .as_u64()
            .filter(|v| (1..=16384).contains(v))
            .map(|n| n as i32)
    };
    let (Some(w), Some(h), Some(vw), Some(vh)) = (
        dimension("w"),
        dimension("h"),
        dimension("viewWidth"),
        dimension("viewHeight"),
    ) else {
        return Err(uoe(vm, "page pixels unavailable"));
    };
    let count = (w * h) as usize;
    let data = reply["rgba"].as_str().unwrap_or_default();
    if count > 160_000 || data.len() != (count * 4).div_ceil(3) * 4 {
        return Err(iae(vm, "invalid snapshot dimensions"));
    }
    let bytes = STANDARD
        .decode(data)
        .map_err(|_| iae(vm, "invalid snapshot encoding"))?;
    if bytes.len() != count * 4 {
        return Err(iae(vm, "invalid snapshot length"));
    }
    let pixels = bytes
        .chunks_exact(4)
        .map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]]))
        .collect();
    graphics::raster::page_image(vm, a[1], [w, h], [vw, vh], pixels)
}

// window.alert has no return value. Both confirm and cancel unblock the same
// continuation; neither can approve a JS confirm(), prompt or permission.
pub(in super::super) fn finish_alert(vm: &mut Vm, a: &[JValue]) -> R {
    let id = a[0].as_obj();
    let Some(token @ JValue::Obj(_)) = vm.instance_field(id, "token") else {
        return Ok(JValue::Null);
    };
    let view = vm.instance_field(id, "view").unwrap_or(JValue::Null);
    let token = jstr(vm, token)?;
    vm.instance_field_set(id, "token", JValue::Null);
    vm.instance_field_set(id, "view", JValue::Null);
    if let Some(Native::BrowserView(state)) = payload(vm, view) {
        let session = state.session.clone();
        request(vm, json!({"op":"finishAlert","session":session,"id":token}))?;
    }
    Ok(JValue::Null)
}

pub(super) fn alert(vm: &mut Vm, view: JValue, event: &Value) -> Result<(), NatErr> {
    let Some(Native::BrowserView(state)) = payload(vm, view) else {
        return Ok(());
    };
    let client = state.chrome_client;
    let token = event["id"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .ok_or_else(|| iae(vm, "invalid alert id"))?;
    let message = event["message"]
        .as_str()
        .filter(|s| s.len() <= 8192)
        .ok_or_else(|| iae(vm, "invalid alert message"))?;
    let result = alloc(vm, "Landroid/webkit/JsResult;", Native::Opaque)?;
    vm.with_native_roots(&[result],|vm,_|{
        let id=new_str(vm,token);
        vm.instance_field_set(result.as_obj(),"token",id);
        vm.instance_field_set(result.as_obj(),"view",view);
        if !client.is_null_ref(){
            let url=new_str(vm,event["url"].as_str().unwrap_or_default());
            let handled=vm.with_native_roots(&[url],|vm,_|{
                let text=new_str(vm,message);
                inv_virt(vm,client,"onJsAlert","(Landroid/webkit/WebView;Ljava/lang/String;Ljava/lang/String;Landroid/webkit/JsResult;)Z",&[view,url,text,result])
            })?;
            if handled.truthy(){return Ok(())}
        }
        finish_alert(vm,&[result])?;
        Ok(())
    })
}
