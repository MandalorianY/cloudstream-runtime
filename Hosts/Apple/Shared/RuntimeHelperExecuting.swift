import Foundation
import Synchronization

/// The host owns process control; the injected adapter owns operation semantics.
protocol RuntimeHelperExecuting: Sendable {
	func perform(_ request: RuntimeHelperRequest, isCancelled: @escaping @Sendable () -> Bool) async throws
		-> RuntimeExecutionResult
}

/// A session owns its cancellation signal; sibling executions never share it.
final class RuntimeExecutionCancellation: Sendable {
	private let stopped = Mutex(false)
	var isCancelled: Bool {
		stopped.withLock { $0 }
	}
	func cancel() {
		stopped.withLock { $0 = true }
	}
}

struct RuntimeExecutionResult {
	let data: Data
	var stateChanged = false
}
