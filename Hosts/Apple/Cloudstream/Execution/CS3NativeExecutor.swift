import Foundation
import ExtensionRuntime

struct CS3ExecutorPolicy {
	static let inProcess = inProcess(
		processors: ProcessInfo.processInfo.activeProcessorCount,
		memoryBytes: ProcessInfo.processInfo.physicalMemory
	)
	static let isolated = Self(workers: 2)

	let workers: Int
	/// A second stack lets the lane run another VM while the first awaits a callback.
	var slots: Int {
		workers * 2
	}
	var stackBudget: Int {
		slots * 8 * 1024 * 1024
	}

	static func inProcess(processors: Int, memoryBytes: UInt64) -> Self {
		// Leave a CPU for the app. Keep the two-lane baseline on smaller devices
		// and add one lane per additional 2 GiB, up to the eight-invocation tier.
		let memoryLanes = max(2, (Int(memoryBytes >> 30) + 1) / 2)
		return Self(workers: min(4, memoryLanes, max(2, processors) - 1))
	}
}

// Rust owns the bounded, thread-safe worker lanes. Swift never moves a parked VM.
// swiftlint:disable:next no_unchecked_sendable
final class CS3NativeExecutor: @unchecked Sendable {
	static let shared = CS3NativeExecutor(.inProcess)
	static let isolated = CS3NativeExecutor(.isolated)
	let admission: RuntimeRequestAdmission
	let handle: OpaquePointer?

	private init(_ policy: CS3ExecutorPolicy) {
		admission = RuntimeRequestAdmission(capacity: policy.slots)
		handle = er_executor_create(policy.workers, policy.stackBudget)
	}

	deinit { er_executor_destroy(handle) }
}
