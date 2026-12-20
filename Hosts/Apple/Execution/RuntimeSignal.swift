import Foundation
import Synchronization

/// Capture the revision before inspecting the queue so a concurrent producer cannot lose a wakeup.
final nonisolated class RuntimeSignal: Sendable {
	private struct State {
		var revision: UInt64 = 0
		var waiting: [UUID: CheckedContinuation<Void, Never>] = [:]
	}
	private let state = Mutex(State())
	var revision: UInt64 {
		state.withLock { $0.revision }
	}

	func notify() {
		let pending = state.withLock { state in
			state.revision &+= 1
			defer { state.waiting.removeAll() }
			return state.waiting
		}
		for waiter in pending.values {
			waiter.resume()
		}
	}

	func wait(after revision: UInt64, milliseconds: Int) async {
		let id = UUID()
		let deadline = ContinuousClock.now.advanced(by: .milliseconds(milliseconds))
		let timer = Task { [self] in
			do { try await Task.sleep(until: deadline, clock: .continuous) } catch { return }
			resume(id)
		}
		defer { timer.cancel() }
		await withTaskCancellationHandler {
			await withCheckedContinuation { continuation in
				state.withLock { state in
					if ContinuousClock.now >= deadline || Task.isCancelled || state.revision != revision {
						continuation.resume()
					} else {
						state.waiting[id] = continuation
					}
				}
			}
		} onCancel: { self.resume(id) }
	}

	private func resume(_ id: UUID) {
		state.withLock { $0.waiting.removeValue(forKey: id) }?.resume()
	}
}
