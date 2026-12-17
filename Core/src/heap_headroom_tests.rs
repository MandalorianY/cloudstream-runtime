//! Host memory policy remains enforced for both objects and native payload growth.
use super::*;
use dexvm::vm::{object::Native, value::JValue};
use std::panic::{catch_unwind, AssertUnwindSafe};

fn context(policy: ExecutionPolicy) -> Context {
    prepare(
        include_bytes!("../../Tests/Fixtures/runtime-fixture.dex"),
        &[],
        policy,
    )
    .unwrap()
}

#[test]
fn object_heavy_extension_can_cross_the_old_200000_object_guard() {
    for policy in [
        ExecutionPolicy::default(),
        ExecutionPolicy::parallel_worker(),
    ] {
        let mut context = context(policy);
        let vm = context.vm();
        let class = vm.ensure_class_by_desc("Ljava/lang/Object;").unwrap();
        let mut last = 0;
        for value in 0..=200_000 {
            last = vm.arena.alloc(class, vec![JValue::Int(value)], None);
        }
        assert!(vm.arena.live_count() > 200_000);
        assert_eq!(vm.arena.get(last).unwrap().fields, [JValue::Int(200_000)]);
        // The next top-level call still collects the transient graph and executes guest code.
        assert_eq!(
            context
                .call("Lapp/cloudstream/RuntimeFixture;", "fields", &[])
                .unwrap(),
            JValue::Int(1129)
        );
        assert!(context.vm().arena.live_count() < 200_000);
    }
}

#[test]
fn normal_and_parallel_calls_keep_distinct_byte_limits() {
    assert_eq!(
        context(ExecutionPolicy::default()).vm().arena.limits.bytes,
        256 * 1024 * 1024
    );
    assert_eq!(
        context(ExecutionPolicy::parallel_worker())
            .vm()
            .arena
            .limits
            .bytes,
        128 * 1024 * 1024
    );
}

#[test]
fn retaining_native_payloads_still_reaches_the_byte_limit() {
    let mut context = context(ExecutionPolicy {
        heap: HeapLimits {
            bytes: 4096,
            objects: 400_000,
        },
        ..ExecutionPolicy::default()
    });
    let vm = context.vm();
    let class = vm.ensure_class_by_desc("Ljava/lang/Object;").unwrap();
    vm.arena.alloc(
        class,
        vec![],
        Some(Native::Str(String::with_capacity(2048))),
    );
    assert!(catch_unwind(AssertUnwindSafe(|| {
        vm.arena.alloc(
            class,
            vec![],
            Some(Native::Str(String::with_capacity(2048))),
        );
    }))
    .is_err());
}

#[test]
fn host_selected_object_limit_is_enforced_independently_of_bytes() {
    let mut context = context(ExecutionPolicy::default());
    let vm = context.vm();
    let class = vm.ensure_class_by_desc("Ljava/lang/Object;").unwrap();
    vm.arena.limits.objects = vm.arena.live_count() + 2;
    vm.arena.alloc(class, vec![], None);
    vm.arena.alloc(class, vec![], None);
    assert!(catch_unwind(AssertUnwindSafe(|| vm.arena.alloc(class, vec![], None))).is_err());
}
