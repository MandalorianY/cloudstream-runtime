import Foundation

enum RuntimeExecutionPhase {
	case hostQueue, nativeGate, nativeExecution
}

enum RuntimeAdmissionError: Error { case queueFull }

/// Bounded invocation ownership with cancellable admission and FIFO within each priority.
actor RuntimeRequestAdmission {
	/// Nested executor admission inherits the host's scheduling class, not the thread QoS.
	@TaskLocal static var currentPriority: RuntimeRequestPriority = .background

	/// Invoked synchronously at each boundary; observers must not block admission.
	@TaskLocal static var observeTiming: (@Sendable (RuntimeExecutionPhase, Duration) -> Void)?

	private struct Waiter {
		let id: UUID
		let priority: RuntimeRequestPriority
		let continuation: CheckedContinuation<Void, any Error>
	}
	private let capacity: Int
	private let availableSlots: (@Sendable () -> Int)?
	private let queueLimit: Int
	private var active = 0
	private var priorityGrants = 0
	private var effectiveCapacity: Int {
		min(capacity, max(1, availableSlots?() ?? capacity))
	}
	private var waiters: [Waiter] = []
	var queuedCount: Int {
		waiters.count
	}
	init(capacity: Int, queueLimit: Int = 64, availableSlots: (@Sendable () -> Int)? = nil) {
		precondition(queueLimit > 0)
		self.queueLimit = queueLimit
		self.availableSlots = availableSlots
		precondition(capacity > 0)
		self.capacity = capacity
	}

	func withPermit<Value: Sendable>(
		priority: RuntimeRequestPriority = RuntimeRequestAdmission.currentPriority,
		phase: RuntimeExecutionPhase = .hostQueue,
		operation: @Sendable () async throws -> Value
	) async throws -> Value {
		do {
			let started = Self.observeTiming.map { _ in ContinuousClock.now }
			defer {
				if let started {
					Self.observeTiming?(phase, started.duration(to: .now))
				}
			}
			try Task.checkCancellation()
			let limit = effectiveCapacity
			drain(to: limit)
			if active < limit {
				active += 1
			} else {
				try await wait(priority: priority)
			}
		}
		defer { release() }
		try Task.checkCancellation()
		return try await Self.$currentPriority.withValue(priority) {
			try await operation()
		}
	}

	private func release() {
		active -= 1
		drain(to: effectiveCapacity)
	}

	/// Shrinking never interrupts active guests. On recovery fill all available slots.
	private func drain(to limit: Int) {
		while active < limit, !waiters.isEmpty {
			let next = nextWaiter()
			priorityGrants = next == 0 ? 0 : priorityGrants + 1
			active += 1
			waiters.remove(at: next).continuation.resume()
		}
	}

	private func nextWaiter() -> Int {
		// Give the oldest waiter a turn after a burst of priority bypasses.
		guard priorityGrants < 8 else {
			return 0
		}
		for priority in RuntimeRequestPriority.allCases.reversed() {
			if let index = waiters.firstIndex(where: { $0.priority == priority }) {
				return index
			}
		}
		return 0
	}

	private func wait(priority: RuntimeRequestPriority) async throws {
		// One extra wave of playback can queue even when background work fills the backlog.
		let reserve = priority == .playback ? capacity : 0
		guard waiters.count < queueLimit + reserve else {
			throw RuntimeAdmissionError.queueFull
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
