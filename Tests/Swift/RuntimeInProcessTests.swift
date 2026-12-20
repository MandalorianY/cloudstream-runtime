import Foundation
import Synchronization
import Testing

struct RuntimeInProcessTests {
	@Test("Queued cancellation reports only the reached gates to the waiting task", .timeLimit(.minutes(1)))
	func admissionTiming() async throws {
		let host = RuntimeRequestAdmission(capacity: 1)
		let native = RuntimeRequestAdmission(capacity: 1)
		let phases = RecordedPhases()
		try await native.withPermit {
			let waiting = Task { [host, native, phases] in
				let observe: @Sendable (RuntimeExecutionPhase, Duration) -> Void = { phase, elapsed in
					#expect(elapsed >= .zero)
					phases.values.withLock { $0.append(phase) }
				}
				try await RuntimeRequestAdmission.$observeTiming.withValue(observe) {
					try await host.withPermit(priority: .playback) {
						try await native.withPermit(phase: .nativeGate) {
							Issue.record("Cancelled invocation executed")
						}
					}
				}
			}
			while await native.queuedCount == 0 {
				try Task.checkCancellation()
				await Task.yield()
			}
			waiting.cancel()
			await #expect(throws: CancellationError.self) { try await waiting.value }
		}
		try await host.withPermit {}
		#expect(phases.values.withLock { $0 } == [.hostQueue, .nativeGate])
	}

	@Test("A pinned snapshot never survives file replacement or removal")
	func packageReplacement() throws {
		let cache = RuntimePackageCache()
		let url = FileManager.default.temporaryDirectory.appending(component: UUID().uuidString)
		defer { try? FileManager.default.removeItem(at: url) }
		let original = Data(repeating: 1, count: 4096)
		let replacement = Data(repeating: 2, count: original.count)
		try original.write(to: url, options: .atomic)
		let first = try cache.load(path: url.path, fingerprint: "pinned")
		let second = try cache.load(path: url.path, fingerprint: "pinned")
		let shared = first.withUnsafeBytes { originalBuffer in
			second.withUnsafeBytes { cachedBuffer in originalBuffer.baseAddress == cachedBuffer.baseAddress }
		}
		#expect(shared)
		try replacement.write(to: url, options: .atomic)
		#expect(try cache.load(path: url.path, fingerprint: "pinned") == replacement)
		#expect(first == original)
		try FileManager.default.removeItem(at: url)
		#expect(throws: (any Error).self) {
			try cache.load(path: url.path, fingerprint: "pinned")
		}
	}

	@Test(
		"Each invocation gets its own broker and concurrent callbacks survive sibling cancellation",
		.timeLimit(.minutes(1))
	)
	func cancellation() async throws {
		let client = InProcessRuntimeClient { Probe(network: $0) }
		let left = Broker()
		let right = Broker()
		let request = RuntimeRequest(
			kind: RuntimeRequest.Kind(rawValue: "example"),
			package: Data(),
			libraries: [],
			request: Data()
		)
		let first = Task { try await client.perform(request, network: left) }
		let second = Task { try await client.perform(request, network: right) }
		defer {
			first.cancel()
			second.cancel()
			left.release()
			right.release()
		}
		await left.waitForStart()
		await right.waitForStart()
		first.cancel()
		await #expect(throws: CancellationError.self) { try await first.value }
		right.release()
		let reply = try await second.value
		#expect(reply.data == right.payload)
		#expect(left.cancelled.withLock { $0 })
		#expect(!right.cancelled.withLock { $0 })
	}

	@Test("Host replies carry state changes only with a successful bounded response")
	func replyBounds() async throws {
		let request = RuntimeRequest(
			kind: RuntimeRequest.Kind(rawValue: "example"),
			package: Data(),
			libraries: [],
			request: Data()
		)
		for count in [1, RuntimeLimits.response + 1] {
			let client = InProcessRuntimeClient { _ in ResultProbe(count: count) }
			let reply = try await client.perform(request)
			if count == 1 {
				#expect(reply.data == Data([42]))
				#expect(reply.failure == nil)
				#expect(reply.stateChanged)
			} else {
				#expect(reply.data.isEmpty)
				#expect(reply.failure == .tooLarge)
				#expect(!reply.stateChanged)
			}
		}
	}

	private final class RecordedPhases: Sendable {
		let values = Mutex<[RuntimeExecutionPhase]>([])
	}

	private struct ResultProbe: RuntimeHostExecuting {
		let count: Int

		func perform(
			_: RuntimeRequest,
			isCancelled _: @escaping @Sendable () -> Bool
		) async throws -> RuntimeExecutionResult {
			RuntimeExecutionResult(data: Data(repeating: 42, count: count), stateChanged: true)
		}
	}

	private struct Probe: RuntimeHostExecuting {
		let network: (any RuntimeHTTPBroker)?

		func perform(
			_: RuntimeRequest,
			isCancelled: @escaping @Sendable () -> Bool
		) async throws -> RuntimeExecutionResult {
			let broker = try #require(network)
			let data: Data = await withCheckedContinuation { continuation in
				broker.submit(.command(Data())) { reply in
					continuation.resume(returning: reply.header)
				}
			}
			if isCancelled() {
				throw CancellationError()
			}
			return RuntimeExecutionResult(data: data)
		}
	}

	private final class Broker: RuntimeHTTPBroker {
		var availableServices: RuntimeServices {
			.http
		}
		let payload = Data(repeating: 42, count: 8192)
		private let pending = Mutex<RuntimeTransportCompletion?>(nil)
		let cancelled = Mutex(false)
		private let started = AsyncStream<Void>.makeStream()

		func waitForStart() async {
			for await _ in started.stream {
				return
			}
		}

		func submit(_: RuntimeTransportInput, finish: @escaping RuntimeTransportCompletion) {
			pending.withLock { $0 = finish }
			started.continuation.yield()
			if cancelled.withLock({ $0 }) {
				release()
			}
		}

		func release() {
			let finish = pending.withLock { value in
				defer { value = nil }
				return value
			}
			finish?(RuntimeTransportReply(header: payload))
		}

		func cancel() {
			cancelled.withLock { $0 = true }
			release()
		}
	}
}
