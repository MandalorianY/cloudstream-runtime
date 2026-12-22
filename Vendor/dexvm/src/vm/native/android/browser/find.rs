//! Search runs on the browser pump, never inline in the guest setter.
//! Only a bounded count crosses the broker, not the page's text.
use super::*;

const LIMIT: usize = 4096;
const SCRIPT: &str = r#"((needle) => {
 const key = 'cloudstream-guest-find';
 const highlights = globalThis.CSS?.highlights;
 highlights?.delete(key);
 const style = document.querySelector('style[data-cloudstream-guest-find]');
 style?.remove();
 if (!needle || !document.body) return 0;
 const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
 const matches = [];
 const escaped = needle.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
 const pattern = new RegExp(escaped, 'giu');
 let visits = 0, bytes = 0;
 for(let node; (node=walker.nextNode());) {
   if (++visits > 50000 || (bytes += node.length) > 4000000) return -1;
   if (!node.parentElement || node.parentElement.closest('script,style,noscript,textarea,[hidden]')) continue;
   pattern.lastIndex = 0;
   for(let match; (match=pattern.exec(node.data));) {
     const range = document.createRange();
     range.setStart(node,match.index);
     range.setEnd(node,pattern.lastIndex);
     if (!range.getClientRects().length) continue;
     if (matches.length >= 4096) return -1;
     matches.push(range);
   }
 }
 if (matches.length && highlights && globalThis.Highlight) {
   const sheet = document.createElement('style');
   sheet.dataset.cloudstreamGuestFind = '';
   sheet.textContent = '::highlight(cloudstream-guest-find){background-color:gold;color:black}';
   document.head.append(sheet);
   highlights.set(key,new Highlight(...matches));
 }
 return matches.length;
})"#;

pub(in super::super) fn listener(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(mut vm,a[0]=>Native::BrowserView(v));
    v.find_listener = a[1];
    Ok(JValue::Null)
}

pub(in super::super) fn queue(vm: &mut Vm, a: &[JValue]) -> R {
    let query = if a[1].is_null_ref() {
        String::new()
    } else {
        jstr(vm, a[1])?
    };
    if query.len() > LIMIT {
        return Err(iae(vm, "browser find query limit"));
    }
    require_payload!(mut vm,a[0]=>Native::BrowserView(v));
    v.find_query = Some(query);
    Ok(JValue::Null)
}

fn evaluate(vm: &mut Vm, receiver: JValue, query: &str) -> R {
    let id = session(vm, receiver)?;
    let script = format!("{SCRIPT}({})", json!(query));
    let response = request(vm, json!({"op":"evaluate","script":script,"session":id}))?;
    let count = response["value"]
        .as_str()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&n| n <= LIMIT)
        .ok_or_else(|| iae(vm, "invalid or excessive browser match count"))?;
    Ok(JValue::Int(count as i32))
}

pub(in super::super) fn clear(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(mut vm,a[0]=>Native::BrowserView(v));
    v.find_query = None;
    evaluate(vm, a[0], "")?;
    Ok(JValue::Null)
}

pub(super) fn deliver(vm: &mut Vm, receiver: JValue) -> R {
    require_payload!(mut vm,receiver=>Native::BrowserView(v));
    let Some(query) = v.find_query.take() else {
        return Ok(JValue::Null);
    };
    let count = evaluate(vm, receiver, &query)?;
    let Some(Native::BrowserView(v)) = payload(vm, receiver) else {
        return Ok(JValue::Null);
    };
    if v.find_listener.is_null_ref() || v.find_query.is_some() {
        return Ok(JValue::Null);
    }
    inv_virt(
        vm,
        v.find_listener,
        "onFindResultReceived",
        "(IIZ)V",
        &[JValue::Int(0), count, JValue::Int(1)],
    )
}
