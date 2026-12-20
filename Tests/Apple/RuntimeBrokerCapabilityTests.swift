import Foundation
import Synchronization
import Testing

struct RuntimeBrokerCapabilityTests {
	@Test("The in-process host uses the supplied broker's HTTP and event capabilities")
	func inProcess() async throws {
		try await check(InProcessRuntimeClient { CloudstreamRuntimeExecution(network: $0, storageRoot: nil) })
	}

	@Test(
		"The optional helper uses the supplied broker's HTTP and event capabilities",
		.enabled(if: RuntimeHelperTestSupport.isEmbedded)
	)
	func isolated() async throws {
		try await check(RuntimeHelperTestSupport.client())
	}

	private func check(_ client: any RuntimeHostClient) async throws {
		let package = try #require(Bundle(for: CapabilityBroker.self)
			.url(forResource: "concurrent-lookup", withExtension: "cs3"))
		let request = Data("""
			{"operation":"home","page":2,"reportHome":true,"useBundledSDK":true,
			"pluginClass":"Lapp/cloudstream/ConcurrentLookupFixture;"}
			""".utf8)
		for services: RuntimeServices in [[], .http, [.http, .events]] {
			let broker = CapabilityBroker(availableServices: services)
			let reply = try await client.perform(
				kind: .execute,
				packagePath: package.path,
				request: request,
				network: broker
			)
			try #require(reply.failure == nil)
			let counts = broker.counts.withLock { $0 }
			if services.contains(.http) {
				let envelope = try JSONSerialization.jsonObject(with: reply.data) as? [String: Any]
				#expect(envelope?["value"] != nil)
				#expect(counts.http == 8)
			} else {
				#expect(counts.http == 0)
			}
			#expect((counts.events > 0) == services.contains(.events))
		}
	}
}

private final nonisolated class CapabilityBroker: RuntimeHTTPBroker {
	let availableServices: RuntimeServices
	let counts = Mutex((http: 0, events: 0))

	init(availableServices: RuntimeServices) {
		self.availableServices = availableServices
	}

	func submit(_ input: RuntimeTransportInput, finish: @escaping RuntimeTransportCompletion) {
		switch input {
		case let .http(request):
			counts.withLock { $0.http += 1 }
			guard let url = URL(string: request.url), url.host == "fixture.example",
			      let index = Int(url.lastPathComponent), (0 ..< 8).contains(index),
			      url.path == "/source/0/\(index)" else {
				return finish(.unavailable)
			}
			let response = RuntimeHTTPResponse(code: 200 + index, headers: [], body: Data([UInt8(index + 1)]))
			finish((try? response.parts()) ?? .unavailable)

		case .event:
			counts.withLock { $0.events += 1 }
			finish(.unavailable)

		case .command,
		     .cancelOutstanding:
			finish(.unavailable)
		}
	}

	func cancel() {}
}
