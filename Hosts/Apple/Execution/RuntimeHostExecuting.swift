import Foundation
import Synchronization

/// The host owns process control; the injected adapter owns operation semantics.
protocol RuntimeHostExecuting: Sendable {
	func perform(_ request: RuntimeRequest, isCancelled: @escaping @Sendable () -> Bool) async throws
		-> RuntimeExecutionResult
}

extension RuntimeHostExecuting {
	/// Both hosts apply the same response limits and failure mapping.
	func boundedReply(
		_ request: RuntimeRequest,
		processID: Int32,
		isCancelled: @escaping @Sendable () -> Bool
	) async -> RuntimeReply {
		do {
			let result = try await perform(request, isCancelled: isCancelled)
			guard result.data.count <= RuntimeLimits.response else {
				throw RuntimeReply.Failure.tooLarge
			}
			return RuntimeReply(
				data: result.data,
				failure: nil,
				processID: processID,
				stateChanged: result.stateChanged
			)
		} catch {
			return RuntimeReply(
				data: Data(),
				failure: (error as? RuntimeReply.Failure) ?? .unavailable,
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
