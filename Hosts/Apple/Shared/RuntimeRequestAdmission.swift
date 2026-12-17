import Foundation

/// Bounded invocation ownership with cancellable admission and FIFO within each priority.
actor RuntimeRequestAdmission {
	private struct Waiter {
		let id: UUID
		let priority: RuntimeRequestPriority
		let continuation: CheckedContinuation<Void, any Error>
	}
	private let capacity: Int
	private var active = 0
	private var waiters: [Waiter] = []
	var queuedCount: Int {
		waiters.count
	}
	init(capacity: Int) {
		precondition(capacity > 0)
		self.capacity = capacity
	}

	func withPermit<Value: Sendable>(
		priority: RuntimeRequestPriority,
		operation: @Sendable () async throws -> Value
	) async throws -> Value {
		try Task.checkCancellation()
		if active < capacity {
			active += 1
		} else {
			try await wait(priority: priority)
		}
		defer { release() }
		try Task.checkCancellation()
		return try await operation()
	}

	private func release() {
		for priority in RuntimeRequestPriority.allCases.reversed() {
			if let next = waiters.firstIndex(where: { $0.priority == priority }) {
				// Transfer the occupied slot before the resumed task can reenter this actor.
				waiters.remove(at: next).continuation.resume()
				return
			}
		}
		active -= 1
	}

	private func wait(priority: RuntimeRequestPriority) async throws {
		guard waiters.count < 64 else {
			throw RuntimeHostError.unavailable
		}
		let id = UUID()
		try await withTaskCancellationHandler {
			try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
				if Task.isCancelled {
					continuation.resume(throwing: CancellationError())
				} else {
					waiters.append(Waiter(id: id, priority: priority, continuation: continuation))
				}
			}
		} onCancel: { Task { await self.cancel(id) } }
	}

	private func cancel(_ id: UUID) {
		guard let index = waiters.firstIndex(where: { $0.id == id }) else {
			return
		}
		waiters.remove(at: index).continuation.resume(throwing: CancellationError())
	}
}
