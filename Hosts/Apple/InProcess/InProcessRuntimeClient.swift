import Foundation

/// Hosts independent interpreters with bounded admission.
/// A cancelled invocation retains its slot until its VM returns.
/// This host shares the app process; it does not provide the iOS helper's isolation.
actor InProcessRuntimeClient: RuntimeHostClient {
	nonisolated let packageCache: RuntimePackageCache? = RuntimePackageCache()
	let admission: RuntimeRequestAdmission
	private let makeExecutor: @Sendable ((any RuntimeHTTPBroker)?) -> any RuntimeHelperExecuting

	init(
		capacity: Int = 2,
		makeExecutor: @escaping @Sendable ((any RuntimeHTTPBroker)?) -> any RuntimeHelperExecuting
	) {
		admission = RuntimeRequestAdmission(capacity: capacity)
		self.makeExecutor = makeExecutor
	}

	func invoke(
		makeRequest: @Sendable () async throws -> RuntimeHelperRequest,
		network: (any RuntimeHTTPBroker)?
	) async throws -> RuntimeHelperReply {
		let request = try await makeRequest()
		try Task.checkCancellation()
		let executor = makeExecutor(network)
		let cancellation = RuntimeExecutionCancellation()
		let reply = await withTaskCancellationHandler {
			let reply: RuntimeHelperReply
			do {
				let result = try await executor.perform(request, isCancelled: { cancellation.isCancelled })
				reply = RuntimeHelperReply(
					data: result.data.count <= RuntimeHelperLimits.response ? result.data : Data(),
					failure: result.data.count <= RuntimeHelperLimits.response ? nil : .tooLarge,
					processID: getpid(),
					stateChanged: result.stateChanged
				)
			} catch {
				reply = RuntimeHelperReply(
					data: Data(),
					failure: (error as? RuntimeHelperReply.Failure) ?? .unavailable,
					processID: getpid()
				)
			}
			return reply
		} onCancel: {
			cancellation.cancel()
			network?.cancel()
		}
		try Task.checkCancellation()
		return reply
	}
}
