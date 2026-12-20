import Foundation

/// Hosts independent interpreters with bounded admission.
/// A cancelled invocation retains its slot until its VM returns.
/// This host shares the app process; it does not provide the iOS helper's isolation.
actor InProcessRuntimeClient: RuntimeHostClient {
	nonisolated let packageCache: RuntimePackageCache? = RuntimePackageCache()
	let admission: RuntimeRequestAdmission
	private let makeExecutor: @Sendable ((any RuntimeHTTPBroker)?) -> any RuntimeHostExecuting

	init(
		capacity: Int = 2,
		availableSlots: (@Sendable () -> Int)? = nil,
		makeExecutor: @escaping @Sendable ((any RuntimeHTTPBroker)?) -> any RuntimeHostExecuting
	) {
		admission = RuntimeRequestAdmission(capacity: capacity, availableSlots: availableSlots)
		self.makeExecutor = makeExecutor
	}

	func invoke(
		makeRequest: @Sendable () async throws -> RuntimeRequest,
		network: (any RuntimeHTTPBroker)?
	) async throws -> RuntimeReply {
		let request = try await makeRequest()
		try Task.checkCancellation()
		let executor = makeExecutor(network)
		let cancellation = RuntimeExecutionCancellation()
		let reply = await withTaskCancellationHandler {
			await executor.boundedReply(request, processID: getpid()) { cancellation.isCancelled }
		} onCancel: {
			cancellation.cancel()
			network?.cancel()
		}
		try Task.checkCancellation()
		return reply
	}
}
