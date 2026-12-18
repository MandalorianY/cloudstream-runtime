import Foundation
import Synchronization
import Testing

struct RuntimeInProcessTests {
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
		let request = RuntimeHelperRequest(
			kind: RuntimeHelperRequest.Kind(rawValue: "example"),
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
		let request = RuntimeHelperRequest(
			kind: RuntimeHelperRequest.Kind(rawValue: "example"),
			package: Data(),
			libraries: [],
			request: Data()
		)
		for count in [1, RuntimeHelperLimits.response + 1] {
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

	private struct ResultProbe: RuntimeHelperExecuting {
		let count: Int

		func perform(
			_: RuntimeHelperRequest,
			isCancelled _: @escaping @Sendable () -> Bool
		) async throws -> RuntimeExecutionResult {
			RuntimeExecutionResult(data: Data(repeating: 42, count: count), stateChanged: true)
		}
	}

	private struct Probe: RuntimeHelperExecuting {
		let network: (any RuntimeHTTPBroker)?

		func perform(
			_: RuntimeHelperRequest,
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
