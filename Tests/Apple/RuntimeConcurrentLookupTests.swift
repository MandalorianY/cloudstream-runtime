import Foundation
import Testing

@Suite("Isolated concurrent provider lookup", .serialized, .enabled(if: RuntimeHelperTestSupport.isEmbedded))
struct RuntimeConcurrentLookupTests {
	@Test("Two independent VMs sustain sixteen overlapping callbacks with maximum-size replies")
	func independentInvocations() async throws {
		let client = RuntimeHelperTestSupport.client()
		async let first: Void = verifyEight(
			operation: "streams",
			bodySize: RuntimeLimits.callbackBody,
			mode: "churn",
			client: client
		)
		async let second: Void = verifyEight(
			operation: "streams",
			bodySize: RuntimeLimits.callbackBody,
			mode: "churn",
			client: client
		)
		try await first
		try await second
	}
	@Test("Eight guest source checks overlap and receive their own reply", arguments: [
		128 * 1024,
		RuntimeLimits.callbackBody,
		8 * 1024 * 1024
	])
	func eightSources(bodySize: Int) async throws {
		try await verifyEight(operation: "streams", bodySize: bodySize)
	}

	@Test("Eight guest requests overlap in search, details and home", arguments: ["search", "details", "home"])
	func eightCatalogRequests(operation: String) async throws {
		try await verifyEight(operation: operation, bodySize: 128 * 1024)
	}

	@Test("Independent home sections overlap and preserve metadata order")
	func independentHomeSections() async throws {
		try await verifyEight(operation: "home", bodySize: 128 * 1024, mode: "sections")
	}

	@Test("Sustained maximum-size traffic and retained response bodies", arguments: ["churn", "keep-first", "retained"])
	func sustainedTraffic(mode: String) async throws {
		try await verifyEight(operation: "streams", bodySize: RuntimeLimits.callbackBody, mode: mode)
	}

	@Test("Oversized source replies leave the healthy replies usable")
	func mixedResponses() async throws {
		try await verifyEight(operation: "streams", bodySize: 128 * 1024, mode: "mixed")
	}

	@Test("A large guest allocation stops under pressure")
	func largeAllocation() async throws {
		try await verifyEight(operation: "streams", bodySize: 128 * 1024, mode: "allocation")
	}

	private func verifyEight(
		operation: String,
		bodySize: Int,
		mode: String? = nil,
		client: IsolatedRuntimeClient? = nil
	) async throws {
		let bundle = Bundle(for: ConcurrentLookupAnchor.self)
		let package = try #require(bundle.url(forResource: "concurrent-lookup", withExtension: "cs3"))
		let request = try JSONSerialization.data(withJSONObject: [
			"operation": operation,
			"page": mode == "sections" ? 2 : 1,
			"query": mode ?? (bodySize > RuntimeLimits.callbackBody ? "oversized" : "fixture"),
			"useBundledSDK": true,
			"pluginClass": "Lapp/cloudstream/ConcurrentLookupFixture;"
		])
		let broker = ConcurrentLookupBroker(bodySize: bodySize, mixed: mode == "mixed")
		let sharedClient = client ?? RuntimeHelperTestSupport.client()
		let reply = try await sharedClient.perform(
			kind: .execute,
			packagePath: package.path,
			request: request,
			network: broker
		)
		try #require(reply.failure == nil)
		let peak = try #require(reply.peakPhysicalFootprint)
		let limit: UInt64 = client == nil ? 25_000_000 : 30_000_000
		#expect(peak > 0 && peak <= limit, "Helper peak footprint was \(peak) bytes")
		try Attachment.record(JSONSerialization.data(withJSONObject: [
			"operation": operation,
			"mode": mode ?? "fixture",
			"peakPhysicalFootprint": peak,
			"independentInvocations": client == nil ? 1 : 2
		]), named: "concurrent-lookup-memory.json")
		let result = try #require(try JSONSerialization.jsonObject(with: reply.data) as? [String: Any])
		let error = result["error"] as? String
		if mode == "allocation" || (mode == "retained" && error != nil) {
			#expect(
				error?.contains("runtime memory budget exceeded") == true,
				Comment(rawValue: error ?? "Missing cutoff")
			)
		} else {
			try #require(error == nil, Comment(rawValue: error ?? ""))
			#expect(result["value"] != nil)
			let expectedRequests = ["churn", "retained", "keep-first"].contains(mode ?? "")
				? 48
				: operation == "home" && mode != "sections" ? 64 : 8
			#expect(broker.requestCount == expectedRequests)
			if operation == "home" {
				let value = try #require(result["value"] as? [String: Any])
				let shelves = try #require(value["shelves"] as? [[String: Any]])
				#expect(shelves.compactMap { $0["title"] as? String } == (0 ..< 8).map { "Section \($0)" })
			}
		}
		#expect(broker.peak == 8)
	}
}

private final class ConcurrentLookupAnchor {}

// All shared state is guarded by the condition used to synchronize the eight callback queues.
// swiftlint:disable:next no_unchecked_sendable
private final class ConcurrentLookupBroker: RuntimeHTTPBroker, @unchecked Sendable {
	var availableServices: RuntimeServices {
		.http
	}
	private let gate = NSCondition()
	private let bodySize: Int
	private let mixed: Bool

	init(bodySize: Int, mixed: Bool) {
		self.bodySize = bodySize
		self.mixed = mixed
	}
	private var arrivals: [Int: Set<Int>] = [:]
	private var outstanding = 0
	private var maximum = 0
	private var stopped = false

	var peak: Int {
		gate.lock()
		defer { gate.unlock() }
		return maximum
	}

	var requestCount: Int {
		gate.lock()
		defer { gate.unlock() }
		return arrivals.values.reduce(0) { $0 + $1.count }
	}

	func submit(_ input: RuntimeTransportInput, finish: @escaping RuntimeTransportCompletion) {
		guard case let .http(request) = input else {
			return finish(RuntimeTransportReply(header: Data(#"{"available":false}"#.utf8)))
		}
		DispatchQueue.global().async { [self] in finish(reply(request)) }
	}

	private func reply(_ request: RuntimeNetworkRequest) -> RuntimeTransportReply {
		guard let url = URL(string: request.url), url.host == "fixture.example",
		      let wave = Int(url.deletingLastPathComponent().lastPathComponent),
		      let index = Int(url.lastPathComponent), (0 ..< 8).contains(index) else {
			return .unavailable
		}
		gate.lock()
		defer {
			outstanding -= 1
			gate.unlock()
		}
		outstanding += 1
		maximum = max(maximum, outstanding)
		arrivals[wave, default: []].insert(index)
		gate.broadcast()
		let deadline = Date(timeIntervalSinceNow: 5)
		while arrivals[wave]?.count != 8, !stopped {
			if !gate.wait(until: deadline) {
				break
			}
		}
		guard arrivals[wave]?.count == 8, !stopped else {
			return .unavailable
		}
		let code = 200 + index
		let size = mixed && !index.isMultiple(of: 2) ? 8 * 1024 * 1024 : bodySize
		let body = Data(repeating: UInt8(wave * 8 + index + 1), count: size)
		return (try? RuntimeHTTPResponse(code: code, headers: [], body: body).parts()) ?? .unavailable
	}
	func cancel() {
		gate.lock()
		stopped = true
		gate.broadcast()
		gate.unlock()
	}
}
