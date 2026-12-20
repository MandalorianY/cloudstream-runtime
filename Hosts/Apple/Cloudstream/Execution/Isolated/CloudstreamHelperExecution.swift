import Foundation
import Darwin
import Synchronization
import XPC

/// The signed helper forwards callbacks through the injected XPC broker.
struct CloudstreamHelperExecution: RuntimeHostExecuting {
	private let session: XPCSession
	private let memory: HelperMemoryPressure
	private let availableServices: RuntimeServices

	static func factory() -> @Sendable (XPCSession, RuntimeServices) -> any RuntimeHostExecuting {
		let memory = HelperMemoryPressure()
		return { CloudstreamHelperExecution(session: $0, memory: memory, availableServices: $1) }
	}

	func perform(
		_ request: RuntimeRequest,
		isCancelled: @escaping @Sendable () -> Bool
	) async throws -> RuntimeExecutionResult {
		try await CloudstreamRuntimeExecution(
			network: HelperNetworkExchange(
				session: session,
				memory: memory,
				isCancelled: isCancelled,
				availableServices: availableServices
			),
			storageRoot: FileManager.default
				.urls(for: .applicationSupportDirectory, in: .userDomainMask)
				.first?
				.appending(component: "CloudstreamExtensionFiles", directoryHint: .isDirectory),
			executor: .isolated,
			shouldStop: { memory.shouldStop(reserving: $0) },
			shouldStopExactAllocation: { memory.shouldStop(reserving: $0, exact: true) }
		).perform(request, isCancelled: isCancelled)
	}
}
private final class HelperNetworkExchange: RuntimeHTTPBroker {
	let availableServices: RuntimeServices
	private let session: XPCSession
	private let memory: HelperMemoryPressure
	private let isCancelled: @Sendable () -> Bool
	init(
		session: XPCSession,
		memory: HelperMemoryPressure,
		isCancelled: @escaping @Sendable () -> Bool,
		availableServices: RuntimeServices
	) {
		self.session = session
		self.memory = memory
		self.isCancelled = isCancelled
		self.availableServices = availableServices
	}
	func cancel() {}
	func submit(_ input: RuntimeTransportInput, finish: @escaping RuntimeTransportCompletion) {
		let control = if case .cancelOutstanding = input {
			true
		} else {
			false
		}
		guard control || (!isCancelled() && !memory.shouldStop()),
		      let packet = try? RuntimeHelperPackets.submission(input) else {
			return finish(.unavailable)
		}
		session.send(message: packet) { [memory, isCancelled] result in
			guard let response = try? result.get(), !isCancelled(), !memory.shouldStop() else {
				return finish(.unavailable)
			}
			finish(RuntimeHelperPackets.transportReply(response) { size in
				!memory.shouldStop(reserving: size * 2, exact: true)
			})
		}
	}
}

/// Stop admitting work with room for an in-flight reply and VM unwind.
private final class HelperMemoryPressure: Sendable {
	private struct Sample {
		var next = ContinuousClock.now
		var nextRelief = ContinuousClock.now
		var footprint: UInt64 = 0
	}
	private let state = Mutex(Sample())

	func shouldStop(reserving bytes: Int = 0, exact: Bool = false) -> Bool {
		state.withLock { sample in
			let now = ContinuousClock.now
			let nearLimit = sample.footprint >= RuntimeHelperMemoryBudget.maximumFootprint - 1_000_000
			// Check real headroom before materializing a large payload on either VM.
			let needsFreshSample = bytes >= (exact ? 16 : 512) * 1024
			if nearLimit || now >= sample.next || needsFreshSample {
				sample.next = now.advanced(by: .milliseconds(1))
				sample.footprint = RuntimeProcessFootprint.sample()?.current ?? sample.footprint
				if now >= sample.nextRelief, sample.footprint >= RuntimeHelperMemoryBudget.reliefThreshold {
					sample.nextRelief = now.advanced(by: .milliseconds(50))
					// The guest collector releases objects before the allocator returns pages.
					_ = malloc_zone_pressure_relief(nil, 0)
					sample.footprint = RuntimeProcessFootprint.sample()?.current ?? sample.footprint
				}
			}
			// Recheck after guest collection rather than latching a transient peak.
			return if exact {
				RuntimeHelperMemoryBudget.exceedsExactAllocation(footprint: sample.footprint, reserving: bytes)
			} else {
				RuntimeHelperMemoryBudget.exceedsAllocation(footprint: sample.footprint, reserving: bytes)
			}
		}
	}

}
