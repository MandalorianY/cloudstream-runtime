import Foundation
import Synchronization

/// Every waiter owns its subscription; cancellation cannot consume a sibling's exit event.
final class RuntimeHelperExit: Sendable {
	private struct State {
		var confirmed = false
		var waiters: [UUID: AsyncStream<Void>.Continuation] = [:]
	}
	private let state = Mutex(State())
	var isConfirmed: Bool {
		state.withLock { $0.confirmed }
	}

	func confirm() {
		let waiters = state.withLock { value in
			value.confirmed = true
			let waiters = Array(value.waiters.values)
			value.waiters.removeAll()
			return waiters
		}
		for waiter in waiters {
			waiter.finish()
		}
	}

	func wait(until deadline: ContinuousClock.Instant) async throws {
		try Task.checkCancellation()
		let id = UUID()
		let (events, signal) = AsyncStream<Void>.makeStream()
		let ready = state.withLock { value in
			guard !value.confirmed else {
				return true
			}
			value.waiters[id] = signal
			return false
		}
		if ready {
			return
		}
		let timeout = Task {
			do { try await Task.sleep(until: deadline, clock: .continuous) } catch { return }
			signal.finish()
		}
		defer {
			timeout.cancel()
			state.withLock { $0.waiters[id] = nil }
			signal.finish()
		}
		var iterator = events.makeAsyncIterator()
		_ = await withTaskCancellationHandler { await iterator.next(isolation: #isolation) } onCancel: {
			signal.finish()
		}
		try Task.checkCancellation()
		guard isConfirmed else {
			throw RuntimeHostError.unavailable
		}
	}
}
