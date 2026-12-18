import Foundation
import Synchronization

/// The host owns process control; the injected adapter owns operation semantics.
protocol RuntimeHelperExecuting: Sendable {
	func perform(_ request: RuntimeHelperRequest, isCancelled: @escaping @Sendable () -> Bool) async throws
		-> RuntimeExecutionResult
}

extension RuntimeHelperExecuting {
	/// Both hosts apply the same response limits and failure mapping.
	func boundedReply(
		_ request: RuntimeHelperRequest,
		processID: Int32,
		isCancelled: @escaping @Sendable () -> Bool
	) async -> RuntimeHelperReply {
		do {
			let result = try await perform(request, isCancelled: isCancelled)
			guard result.data.count <= RuntimeHelperLimits.response else {
				throw RuntimeHelperReply.Failure.tooLarge
			}
			return RuntimeHelperReply(
				data: result.data,
				failure: nil,
				processID: processID,
				stateChanged: result.stateChanged
			)
		} catch {
			return RuntimeHelperReply(
				data: Data(),
				failure: (error as? RuntimeHelperReply.Failure) ?? .unavailable,
				processID: processID
			)
		}
	}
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
