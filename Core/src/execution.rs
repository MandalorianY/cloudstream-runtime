//! Create fresh, bounded VM instances from bytes or a prepared program.

use crate::{Context, HeapLimits, PreparedProgram};
use dexvm::SandboxOptions;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub struct ExecutionPolicy {
    pub deadline: Duration,
    pub instructions: i64,
    pub depth: usize,
    pub heap: HeapLimits,
}
impl Default for ExecutionPolicy {
    fn default() -> Self {
        Self {
            deadline: Duration::from_secs(60),
            instructions: 5_000_000,
            depth: 128,
            heap: HeapLimits {
                bytes: 256 * 1024 * 1024,
                objects: 400_000,
            },
        }
    }
}
impl ExecutionPolicy {
    pub fn evaluation() -> Self {
        Self {
            deadline: Duration::from_secs(5),
            instructions: 500_000,
            depth: 64,
            heap: HeapLimits::default(),
        }
    }

    /// Smaller native allocation budget for host-owned concurrent invocation groups.
    pub fn parallel_worker() -> Self {
        Self {
            heap: HeapLimits {
                bytes: 128 * 1024 * 1024,
                objects: 400_000,
            },
            ..Self::default()
        }
    }
}

/// A fresh context owns its VM on the calling thread. Persistence remains host-owned.
pub fn prepare(
    package: &[u8],
    libraries: &[&[u8]],
    policy: ExecutionPolicy,
) -> Result<Context, String> {
    let context = Context::new_with_libraries(package, libraries, SandboxOptions::default())
        .map_err(|error| error.to_string())?;
    Ok(configure(context, policy))
}

pub fn prepare_program(
    program: &PreparedProgram,
    policy: ExecutionPolicy,
) -> Result<Context, String> {
    let context = Context::from_prepared(program, SandboxOptions::default())
        .map_err(|error| error.to_string())?;
    Ok(configure(context, policy))
}

fn configure(mut context: Context, policy: ExecutionPolicy) -> Context {
    context.disable_shared_preferences_persistence();
    let vm = context.vm();
    vm.execution.deadline = Some(Instant::now() + policy.deadline);
    vm.arena.enforce_limits = true;
    vm.arena.limits = policy.heap;
    vm.budget = policy.instructions;
    vm.depth_limit = policy.depth;
    context
}
