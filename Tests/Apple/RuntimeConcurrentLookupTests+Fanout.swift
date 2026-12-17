import Foundation
import Testing

extension RuntimeConcurrentLookupTests {
	@Test("Fifty source jobs retry and fetch two maximum-size replies each", arguments: [false, true])
	func sourceFanout(retainReplies: Bool) async throws {
		let package = try #require(Bundle(for: SourceFanoutBroker.self)
			.url(forResource: "concurrent-lookup", withExtension: "cs3"))
		let mode = retainReplies ? "fanout-retained" : "fanout"
		let request = try JSONSerialization.data(withJSONObject: [
			"operation": "streams",
			"query": mode,
			"useBundledSDK": true,
			"pluginClass": "Lapp/cloudstream/ConcurrentLookupFixture;"
		])
		let broker = SourceFanoutBroker()
		let started = ContinuousClock.now
		let reply = try await RuntimeHelperTestSupport.client().perform(
			kind: .execute,
			packagePath: package.path,
			request: request,
			network: broker
		)
		let elapsed = started.duration(to: .now).components
		let output = (try? JSONSerialization.jsonObject(with: reply.data)) as? [String: Any]
		let error = output?["error"] as? String
		let snapshot = broker.snapshot
		try Attachment.record(JSONSerialization.data(withJSONObject: [
			"mode": mode,
			"scheduledSources": SourceFanoutBroker.sources,
			"requests": snapshot.requests,
			"fullReplies": snapshot.bodies,
			"plannedPayloadBytes": SourceFanoutBroker.fullReplies * RuntimeHelperLimits.callbackBody,
			"offeredPayloadBytes": snapshot.bodies * RuntimeHelperLimits.callbackBody,
			"peakConcurrentRequests": snapshot.peak,
			"peakPhysicalFootprint": reply.peakPhysicalFootprint ?? 0,
			"elapsedMilliseconds": elapsed.seconds * 1000 + elapsed.attoseconds / 1_000_000_000_000_000,
			"outcome": reply.failure?.rawValue ?? error ?? "completed"
		]), named: "source-fanout-memory.json")
		try #require(reply.failure == nil)
		let peak = try #require(reply.peakPhysicalFootprint)
		let result = try #require(output)
		#expect(peak > 0 && peak <= RuntimeHelperMemoryBudget.maximumFootprint)
		#expect(snapshot.peak == 8)
		if retainReplies {
			#expect(
				error?.contains("runtime memory budget exceeded") == true,
				Comment(rawValue: error ?? "Missing cutoff")
			)
			#expect(snapshot.bodies < SourceFanoutBroker.fullReplies)
		} else {
			try #require(error == nil, Comment(rawValue: error ?? ""))
			#expect(result["value"] != nil)
			#expect(snapshot.requests == SourceFanoutBroker.sources + SourceFanoutBroker.fullReplies)
			#expect(snapshot.bodies == SourceFanoutBroker.fullReplies)
		}
	}
}

// The condition guards counters and releases the first eight callbacks together.
// swiftlint:disable:next no_unchecked_sendable
private final class SourceFanoutBroker: RuntimeHTTPBroker, @unchecked Sendable {
	var availableServices: RuntimeServices {
		.http
	}
	struct Snapshot {
		let requests: Int
		let bodies: Int
		let peak: Int
	}

	static let sources = 50
	static let fullReplies = sources * 2
	private static let retry = Data(#"{"code":503,"headers":[]}"#.utf8)
	private static let header = Data(#"{"code":200,"headers":[]}"#.utf8)
	private static let payload: Data = {
		var data = Data(count: RuntimeHelperLimits.callbackBody)
		data.withUnsafeMutableBytes { (bytes: UnsafeMutableRawBufferPointer) in
			var state: UInt32 = 234_567
			for index in bytes.indices {
				state ^= state << 13
				state ^= state >> 17
				state ^= state << 5
				bytes[index] = UInt8(truncatingIfNeeded: state)
			}
		}
		return data
	}()
	private let condition = NSCondition()
	private var seen = Set<Int>()
	private var bodies = 0
	private var active = 0
	private var maximum = 0
	private var stopped = false

	var snapshot: Snapshot {
		condition.lock()
		defer { condition.unlock() }
		return Snapshot(requests: seen.count, bodies: bodies, peak: maximum)
	}

	func submit(_ input: RuntimeTransportInput, finish: @escaping RuntimeTransportCompletion) {
		guard case let .http(request) = input else {
			return finish(RuntimeTransportReply(header: Data(#"{"available":false}"#.utf8)))
		}
		DispatchQueue.global().async { [self] in finish(reply(request)) }
	}

	private func reply(_ request: RuntimeNetworkRequest) -> RuntimeTransportReply {
		guard let url = URL(string: request.url), url.host == "fixture.example",
		      let source = Int(url.deletingLastPathComponent().lastPathComponent),
		      (0 ..< Self.sources).contains(source),
		      let stage = Int(url.lastPathComponent), (0 ... 2).contains(stage),
		      admit(source: source, stage: stage) else {
			return .unavailable
		}
		defer {
			condition.lock()
			active -= 1
			condition.unlock()
		}
		guard stage > 0 else {
			return RuntimeTransportReply(header: Self.retry)
		}
		var payload = Self.payload
		let marker = UInt8(source * 2 + stage)
		payload[0] = marker
		payload[payload.index(before: payload.endIndex)] = marker
		return RuntimeTransportReply(header: Self.header, body: payload)
	}

	private func admit(source: Int, stage: Int) -> Bool {
		condition.lock()
		defer { condition.unlock() }
		guard !stopped, seen.insert(source * 3 + stage).inserted else {
			return false
		}
		active += 1
		maximum = max(maximum, active)
		condition.broadcast()
		let deadline = Date(timeIntervalSinceNow: 5)
		while seen.count < 8, !stopped, condition.wait(until: deadline) {}
		guard seen.count >= 8, !stopped else {
			active -= 1
			return false
		}
		if stage > 0 {
			bodies += 1
		}
		return true
	}

	func cancel() {
		condition.lock()
		stopped = true
		condition.broadcast()
		condition.unlock()
	}
}
