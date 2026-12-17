import Foundation
import Synchronization
import Testing

@Suite("Independent iOS runtime invocations", .serialized, .enabled(if: RuntimeHelperTestSupport.isEmbedded))
struct RuntimeInvocationConcurrencyTests {
	@Test("Two VMs overlap in one helper and preserve separate HTTP replies and preferences")
	func independentReplies() async throws {
		let client = RuntimeHelperTestSupport.client()
		let overlap = InvocationOverlap()
		let first = InvocationBroker(code: 201, overlap: overlap)
		let second = InvocationBroker(code: 202, overlap: overlap)
		async let left = execute(client, broker: first)
		async let right = execute(client, broker: second)
		let replies = try await [left, right]
		#expect(overlap.count == 2)
		#expect(replies[0].processID == replies[1].processID)
		for (index, reply) in replies.enumerated() {
			try verify(reply, status: 201 + index)
		}
	}

	@Test("Cancelling one VM leaves its sibling alive and able to complete", arguments: ["sleep", "jsloop"])
	func independentCancellation(attack: String) async throws {
		let (events, started) = AsyncStream<Int32>.makeStream()
		defer { started.finish() }
		let client = RuntimeHelperTestSupport.client(onStarted: { started.yield($0) })
		let hostile = try request(attack: attack)
		let running = Task { try await client.perform(hostile, network: InvocationBroker(code: 200, immediate: true)) }
		defer { running.cancel() }
		var notifications = events.makeAsyncIterator()
		let pid = try #require(await notifications.next())
		let broker = InvocationBroker(code: 207)
		let sibling = Task { try await execute(client, broker: broker) }
		defer { sibling.cancel()
			broker.release()
		}
		try #require(await broker.waitUntilRequested())
		let start = ContinuousClock.now
		running.cancel()
		await #expect(throws: CancellationError.self) { try await running.value }
		#expect(start.duration(to: .now) < .seconds(2))
		broker.release()
		let reply = try await sibling.value
		#expect(reply.processID == pid)
		try verify(reply, status: 207)
		let recovered = try await execute(client, broker: InvocationBroker(code: 208, immediate: true))
		#expect(recovered.processID != pid)
		try verify(recovered, status: 208)
	}

	@Test("A guest deadline cancels only its own VM while another invocation holds the helper")
	func independentDeadline() async throws {
		let client = RuntimeHelperTestSupport.client(timeout: .seconds(2))
		let broker = InvocationBroker(code: 209)
		let sibling = Task { try await execute(client, broker: broker) }
		defer { sibling.cancel()
			broker.release()
		}
		try #require(await broker.waitUntilRequested())
		// Use a short guest deadline while the healthy invocation keeps its normal budget.
		let hostile = try request(attack: "sleep", timeout: 1000)
		let expired = try await client.perform(hostile, network: InvocationBroker(code: 200, immediate: true))
		#expect(String(data: expired.data, encoding: .utf8)?.contains("deadline exceeded") == true)
		broker.release()
		let reply = try await sibling.value
		#expect(reply.processID == expired.processID)
		try verify(reply, status: 209)
	}

	@Test("A host deadline drains only its own VM and preserves a healthy sibling")
	func independentHostDeadline() async throws {
		let identifiers = Mutex<[Int32]>([])
		let client = RuntimeHelperTestSupport.client(onStarted: { pid in identifiers.withLock { $0.append(pid) } })
		let broker = InvocationBroker(code: 210)
		let sibling = Task { try await execute(client, broker: broker) }
		defer { sibling.cancel()
			broker.release()
		}
		try #require(await broker.waitUntilRequested())
		let hostile = try request(attack: "sleep", timeout: 1000, guestTimeout: 60000)
		await #expect(throws: RuntimeHostError.unavailable) {
			try await client.perform(hostile, network: InvocationBroker(code: 200, immediate: true))
		}
		broker.release()
		let reply = try await sibling.value
		#expect(identifiers.withLock { $0.count == 2 && Set($0) == [reply.processID] })
		try verify(reply, status: 210)
	}

	private func execute(
		_ client: IsolatedRuntimeClient,
		broker: InvocationBroker
	) async throws -> RuntimeHelperReply {
		let package = try fixture("isolation-http")
		let data = try JSONSerialization.data(withJSONObject: [
			"operation": "describe",
			"pluginClass": "Lapp/cloudstream/IsolationFixture$HTTPPlugin;",
			"useBundledSDK": true
		])
		return try await client.perform(kind: .execute, packagePath: package, request: data, network: broker)
	}

	private func request(attack: String, timeout: Int? = nil, guestTimeout: Int? = nil) throws -> RuntimeHelperRequest {
		let name = attack == "sleep" ? "SleepPlugin" : "JSLoopPlugin"
		return try RuntimeHelperRequest(
			kind: .execute,
			package: Data(contentsOf: URL(fileURLWithPath: fixture("hostile-" + attack))),
			libraries: [],
			request: JSONSerialization.data(withJSONObject: [
				"operation": "describe",
				"pluginClass": "Lapp/cloudstream/SecurityFixture$" + name + ";",
				"useBundledSDK": true,
				"executionTimeoutMillis": guestTimeout ?? timeout ?? 60000
			]),
			executionTimeoutMillis: timeout
		)
	}

	private func fixture(_ name: String) throws -> String {
		try #require(Bundle(for: InvocationFixtureAnchor.self).url(forResource: name, withExtension: "cs3")).path
	}

	private func verify(_ reply: RuntimeHelperReply, status: Int) throws {
		try #require(reply.failure == nil)
		let peak = try #require(reply.peakPhysicalFootprint)
		#expect(peak > 0 && peak < 30_000_000, "Helper peak was \(peak) bytes")
		try Attachment.record(JSONSerialization.data(withJSONObject: [
			"status": status,
			"processID": reply.processID,
			"peakPhysicalFootprint": peak
		]), named: "invocation-\(status).json")
		let envelope = try #require(JSONSerialization.jsonObject(with: reply.data) as? [String: Any])
		try #require(
			envelope["error"] == nil || envelope["error"] is NSNull,
			Comment(rawValue: String(describing: envelope["error"]))
		)
		let decoded = try JSONDecoder().decode(PreferenceReply.self, from: reply.data)
		#expect(decoded.preferences["isolation"]?["status"]?.integer == Int64(status))
	}
	private struct StatusValue: Decodable { let integer: Int64? }
	private struct PreferenceReply: Decodable { let preferences: [String: [String: StatusValue]] }
}

private final class InvocationFixtureAnchor {}

// The condition protects all mutable state and releases its lock while callbacks wait.
// swiftlint:disable:next no_unchecked_sendable
private final class InvocationOverlap: @unchecked Sendable {
	private let condition = NSCondition()
	private var arrived = 0
	var count: Int {
		condition.lock()
		defer { condition.unlock() }
		return arrived
	}
	func meet() {
		condition.lock()
		defer { condition.unlock() }
		arrived += 1
		condition.broadcast()
		let deadline = Date(timeIntervalSinceNow: 5)
		while arrived < 2 {
			if !condition.wait(until: deadline) {
				break
			}
		}
	}
}

// The condition protects request/cancellation state; the AsyncStream publishes entry without polling.
// swiftlint:disable:next no_unchecked_sendable
private final class InvocationBroker: RuntimeHTTPBroker, @unchecked Sendable {
	var availableServices: RuntimeServices {
		.http
	}
	private let condition = NSCondition()
	private let code: Int
	private let overlap: InvocationOverlap?
	private var released: Bool
	private var cancelled = false
	private let requests: AsyncStream<Void>
	private let requested: AsyncStream<Void>.Continuation

	init(code: Int, overlap: InvocationOverlap? = nil, immediate: Bool = false) {
		self.code = code
		self.overlap = overlap
		released = immediate || overlap != nil
		(requests, requested) = AsyncStream<Void>.makeStream()
	}
	func waitUntilRequested() async -> Bool {
		var iterator = requests.makeAsyncIterator()
		return await iterator.next() != nil
	}
	func submit(_ input: RuntimeTransportInput, finish: @escaping RuntimeTransportCompletion) {
		guard case let .http(request) = input else {
			return finish(RuntimeTransportReply(header: Data(#"{"available":false}"#.utf8)))
		}
		DispatchQueue.global().async { [self] in finish(reply(request)) }
	}

	private func reply(_ request: RuntimeNetworkRequest) -> RuntimeTransportReply {
		guard request.url == "https://fixture.example/isolated" else {
			return .unavailable
		}
		requested.yield(())
		overlap?.meet()
		condition.lock()
		defer { condition.unlock() }
		let deadline = Date(timeIntervalSinceNow: 8)
		while !released, !cancelled {
			if !condition.wait(until: deadline) {
				break
			}
		}
		return RuntimeTransportReply(
			header: Data(#"{"code":\#(cancelled ? 599 : code),"headers":[]}"#.utf8),
			body: Data()
		)
	}
	func release() {
		condition.lock()
		released = true
		condition.broadcast()
		condition.unlock()
	}
	func cancel() {
		requested.finish()
		condition.lock()
		cancelled = true
		condition.broadcast()
		condition.unlock()
	}
}
