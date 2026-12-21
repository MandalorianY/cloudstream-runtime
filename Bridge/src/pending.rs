//! Owned inputs and same-thread execution.
use crate::host::{Failure, HostCapabilities, Invocation};
use std::sync::Arc;
type Output = Result<String, Failure>;

pub struct OwnedInvocation {
    pub adapter: String,
    pub package: Arc<[u8]>,
    pub libraries: Vec<Arc<[u8]>>,
    pub request: String,
}

mod resumable;
pub(crate) use resumable::build;
pub use resumable::{Completion, Execution, OperationKind, Reply, Step, Submission, STACK_BYTES};

impl OwnedInvocation {
    fn execute(self, host: &HostCapabilities) -> Output {
        let libraries: Vec<_> = self.libraries.iter().map(AsRef::as_ref).collect();
        Invocation {
            adapter: &self.adapter,
            package: &self.package,
            libraries: &libraries,
            request: &self.request,
        }
        .execute(host)
    }
}
