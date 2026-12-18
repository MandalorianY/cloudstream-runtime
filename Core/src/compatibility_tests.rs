//! Contract tests for shared Android/Java shims; no network or package fixtures.
use dexvm::permission::{NetworkPermission, Permission};
use dexvm::vm::native::http::{HttpData, HttpResp};
use dexvm::vm::{error::JvmError, object::Native, value::JValue, Vm};
use std::{cell::RefCell, rc::Rc};

fn call(vm: &mut Vm, object: JValue, name: &str, signature: &str, args: Vec<JValue>) -> JValue {
    vm.invoke_virtual_args(object, name, signature, args)
        .unwrap()
}

fn instance(vm: &mut Vm, descriptor: &str) -> JValue {
    let class = vm.ensure_class_by_desc(descriptor).unwrap();
    JValue::Obj(vm.alloc_instance(class).unwrap())
}

mod browser;
mod java_values;
mod json;
mod kotlin;
mod transport;
