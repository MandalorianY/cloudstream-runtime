import Observation

/// Wait for observable registration changes with one deadline, without periodic discovery wakes.
@MainActor
enum RuntimeHelperDiscovery {
	static func first<Value: Sendable>(
		timeout: Duration = .seconds(2),
		read: @escaping @MainActor @Sendable () -> Value?
	) async throws -> Value {
		try Task.checkCancellation()
		if let value = read() {
			return value
		}
		return try await withThrowingTaskGroup(of: Value.self) { group in
			group.addTask { try await observe(read) }
			group.addTask { try await Task.sleep(for: timeout)
				throw RuntimeHostError.unavailable
			}
			defer { group.cancelAll() }
			guard let value = try await group.next() else {
				throw RuntimeHostError.unavailable
			}
			try Task.checkCancellation()
			return value
		}
	}
	private static func observe<Value: Sendable>(_ read: @escaping @MainActor @Sendable () -> Value?) async throws
		-> Value {
		for await value in Observations(read) {
			try Task.checkCancellation()
			if let value {
				return value
			}
		}
		throw CancellationError()
	}
}
