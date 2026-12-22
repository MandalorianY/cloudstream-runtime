import Foundation
import Testing
import XPC

struct RuntimeWireTests {
	@Test("XPC preserves ordered headers, timeout presence, proxy and binary payloads")
	func submissionFields() throws {
		for body in [nil, Data(), Data([0, 255])] {
			let request = RuntimeNetworkRequest(
				url: "https://example.invalid/",
				method: "POST",
				headers: [["A", "1"], ["A", "2"]],
				body: body,
				connectTimeoutMillis: nil,
				readTimeoutMillis: 0,
				followRedirects: false,
				useCaches: true,
				poolEpoch: UInt32.max,
				proxy: RuntimeProxyRoute(kind: .socks5, host: "example.invalid", port: 1080),
				clientIdentity: body == nil ? [] : [Data([0, 255]), Data([1]), Data([2])]
			)
			let packet = try RuntimeHelperPackets.submission(.http(request))
			guard case let .http(decoded) = RuntimeHelperPackets.submission(packet) else {
				Issue.record("Missing request")
				return
			}
			#expect(decoded.clientIdentity == request.clientIdentity)
			#expect(decoded.poolEpoch == UInt32.max)
			#expect(decoded.headers == request.headers)
			#expect(decoded.body == body)
			#expect(decoded.connectTimeoutMillis == nil)
			#expect(decoded.readTimeoutMillis == 0)
			#expect(decoded.proxy?.port == 1080)
			#expect(decoded.proxy?.kind == .socks5)
			#expect(!decoded.followRedirects && decoded.useCaches)
		}
		let packet = try RuntimeHelperPackets.submission(.cancelOutstanding)
		guard case .cancelOutstanding = RuntimeHelperPackets.submission(packet) else {
			Issue.record("Missing cancellation")
			return
		}
	}

	@Test("HTTP identity framing rejects missing, truncated and oversized credentials")
	func malformedIdentity() throws {
		func packet(_ parts: [Data], body: Data? = nil) throws -> XPCDictionary {
			try RuntimeHelperPackets.submission(.http(RuntimeNetworkRequest(
				url: "https://example.invalid/",
				method: "POST",
				headers: [],
				body: body,
				connectTimeoutMillis: nil,
				readTimeoutMillis: nil,
				followRedirects: false,
				useCaches: false,
				poolEpoch: 0,
				proxy: nil,
				clientIdentity: parts
			)))
		}
		let one = Data([1])
		let full = Data(repeating: 1, count: RuntimeLimits.identityPartBytes)
		for parts in [[one], [one, Data()], [one, full + one], [full, full, full, full, one]] {
			#expect(throws: RuntimeHostError.self) { try packet(parts) }
		}
		#expect(throws: RuntimeHostError.self) {
			try packet([full, full], body: Data(repeating: 1, count: RuntimeLimits.httpRequestBytes - 2 * full.count))
		}
		let encoded = try packet([one, one])
		encoded.withUnsafeUnderlyingDictionary { dictionary in
			let parts = xpc_array_create(nil, 0)
			xpc_array_set_int64(parts, XPC_ARRAY_APPEND, 1)
			xpc_array_set_int64(parts, XPC_ARRAY_APPEND, 2)
			xpc_dictionary_set_value(dictionary, "clientIdentity", parts)
		}
		#expect(RuntimeHelperPackets.submission(encoded) == nil)
		encoded.withUnsafeUnderlyingDictionary { dictionary in
			xpc_dictionary_set_value(dictionary, "clientIdentity", nil)
		}
		#expect(RuntimeHelperPackets.submission(encoded) == nil)
	}

	@Test("HTTP metadata keeps duplicate headers and raw redirect fields")
	func typedMetadata() throws {
		let redirect = RuntimeHTTPResponse.Redirect(url: "u", method: "M", headerNames: ["X"])
		let response = RuntimeHTTPResponse(
			redirect: redirect,
			code: 206,
			headers: [["X", "1"], ["X", "2"]],
			body: nil,
			mediaPrefix: Data([255])
		)
		let parts = try response.parts()
		let expected: [UInt8] = [
			0,
			206,
			0,
			2,
			0,
			1,
			88,
			0,
			1,
			49,
			0,
			1,
			88,
			0,
			1,
			50,
			0,
			1,
			0,
			1,
			117,
			0,
			1,
			77,
			0,
			1,
			0,
			1,
			88,
			0,
			1,
			255
		]
		#expect(parts.header == Data(expected))
	}

	@Test("Isolated replies preserve empty bodies and enforce pressure before copying payloads")
	func isolatedReply() {
		let metadata = Data([0, 200, 0, 0, 0, 0, 0, 0])
		for body in [nil, Data(), Data([0, 255, 0])] {
			let packet = RuntimeHelperPackets.httpResponse(RuntimeTransportReply(header: metadata, body: body))
			let decoded = RuntimeHelperPackets.transportReply(packet) { _ in true }
			#expect(decoded.header == metadata)
			#expect(decoded.body == body)
			if body != nil {
				let refused = RuntimeHelperPackets.transportReply(packet) { _ in false }
				#expect(refused.header.isEmpty)
				#expect(refused.body == nil)
			}
		}
		let large = Data(repeating: 1, count: RuntimeLimits.callbackBody + 1)
		let packet = RuntimeHelperPackets.httpResponse(RuntimeTransportReply(header: metadata, body: large))
		let refused = RuntimeHelperPackets.transportReply(packet) { _ in true }
		#expect(refused.header.isEmpty)
		#expect(refused.body == nil)
	}

	@Test("Allocation admission reserves unwind headroom before materializing large guest buffers")
	func allocationHeadroom() {
		#expect(!RuntimeHelperMemoryBudget.exceedsAllocation(footprint: 16_000_000, reserving: 8 * 1024 * 1024))
		#expect(RuntimeHelperMemoryBudget.exceedsAllocation(footprint: 21_000_000, reserving: 8 * 1024 * 1024))
		#expect(!RuntimeHelperMemoryBudget.exceedsAllocation(footprint: 27_000_000, reserving: 16 * 1024))
		#expect(RuntimeHelperMemoryBudget.exceedsAllocation(footprint: 27_000_000, reserving: 1_000_000))
		#expect(RuntimeHelperMemoryBudget.exceedsAllocation(footprint: 29_250_000, reserving: 16 * 1024))
		#expect(!RuntimeHelperMemoryBudget.exceedsAllocation(footprint: 26_000_000, reserving: 8 * 8))
		#expect(!RuntimeHelperMemoryBudget.exceedsAllocation(footprint: 29_800_000, reserving: 64))
		#expect(RuntimeHelperMemoryBudget.exceedsAllocation(footprint: 30_000_000, reserving: 0))
		#expect(RuntimeHelperMemoryBudget.exceedsAllocation(footprint: 30_000_000, reserving: 1))
		#expect(RuntimeHelperMemoryBudget.exceedsAllocation(footprint: 1, reserving: Int.max))
		#expect(!RuntimeHelperMemoryBudget.exceedsExactAllocation(footprint: 25_000_000, reserving: 2_500_000))
		#expect(RuntimeHelperMemoryBudget.exceedsExactAllocation(footprint: 26_000_000, reserving: 2_500_000))
		#expect(!RuntimeHelperMemoryBudget.exceedsExactAllocation(footprint: 28_850_000, reserving: 64))
		#expect(RuntimeHelperMemoryBudget.exceedsExactAllocation(footprint: 29_500_000, reserving: 64))
		#expect(RuntimeHelperMemoryBudget.exceedsExactAllocation(footprint: 30_000_000, reserving: 0))
	}

	@Test("Portable request and library-count ceilings match XPC preflight")
	func invocationLimits() {
		for extra in 0 ... 1 {
			let request = RuntimeRequest(
				kind: RuntimeRequest.Kind(rawValue: "example"),
				package: Data(),
				libraries: [],
				request: Data(count: RuntimeLimits.request + extra)
			)
			let libraries = RuntimeRequest(
				kind: request.kind,
				package: Data(),
				libraries: Array(repeating: Data([1]), count: RuntimeLimits.libraryCount + extra),
				request: Data()
			)
			for invocation in [request, libraries] {
				#expect(invocation.isBounded == (extra == 0))
				let packet = RuntimeHelperPackets.request(invocation)
				#expect((RuntimeHelperPackets.request(packet) != nil) == (extra == 0))
			}
		}
	}

	@Test("Execution budgets are bounded and omitted timeouts retain the default")
	func executionBudgets() throws {
		for budget in [-1, 0, 999, 180_001] {
			let request = RuntimeRequest(
				kind: RuntimeRequest.Kind(rawValue: "example"),
				package: Data(),
				libraries: [],
				request: Data(),
				executionTimeoutMillis: budget
			)
			#expect(!request.isBounded)
		}
		let request = RuntimeRequest(
			kind: RuntimeRequest.Kind(rawValue: "example"),
			package: Data(),
			libraries: [],
			request: Data(),
			executionTimeoutMillis: 180_000
		)
		#expect(request.isBounded)
		let decoded = try #require(RuntimeHelperPackets.request(RuntimeHelperPackets.request(request))).invocation
		#expect(decoded.executionTimeoutMillis == 180_000)
		let defaultTimeout = try #require(
			RuntimeHelperPackets.request(RuntimeHelperPackets.request(.cancel))
		).invocation
		#expect(defaultTimeout.executionTimeoutMillis == nil && defaultTimeout.isBounded)
	}
	@Test("The transport preserves an arbitrary adapter operation without interpreting it")
	func arbitraryOperation() throws {
		let request = RuntimeRequest(
			kind: RuntimeRequest.Kind(rawValue: "fixture.echo"),
			package: Data([1, 2]),
			libraries: [],
			request: Data("headless".utf8),
			fingerprint: String(repeating: "a", count: 64),
			storageIdentity: "package-id"
		)
		let decoded = try #require(RuntimeHelperPackets.request(RuntimeHelperPackets.request(request))).invocation
		#expect(decoded.kind.rawValue == "fixture.echo")
		#expect(decoded.fingerprint == request.fingerprint)
		#expect(decoded.storageIdentity == "package-id")
		let reply = RuntimeReply(
			data: Data(),
			failure: nil,
			processID: 1,
			peakPhysicalFootprint: 32,
			stateChanged: true
		)
		let completed = try #require(RuntimeHelperPackets.reply(RuntimeHelperPackets.completed(reply)))
		#expect(completed.stateChanged && completed.peakPhysicalFootprint == 32)
		#expect(decoded.request == Data("headless".utf8))
		#expect(decoded.version == 1)
	}

	@Test("Isolated invocations carry only the calling broker's advertised services")
	func brokerCapabilities() throws {
		let request = RuntimeRequest(
			kind: RuntimeRequest.Kind(rawValue: "example"),
			package: Data(),
			libraries: [],
			request: Data(),
			fingerprint: "fixture",
			storageIdentity: "test",
			executionTimeoutMillis: 1000
		)
		for services: RuntimeServices in [[], .http, [.http, .events]] {
			let packet = RuntimeHelperPackets.request(request, availableServices: services)
			let decoded = try #require(RuntimeHelperPackets.request(packet))
			#expect(decoded.availableServices == services)
		}
		for version: Int64 in [1, 2] {
			var old = RuntimeHelperPackets.request(request)
			old["version"] = version
			#expect(RuntimeHelperPackets.request(old) == nil)
		}
		var invalid = RuntimeHelperPackets.request(request)
		invalid["services"] = UInt64.max
		#expect(RuntimeHelperPackets.request(invalid) == nil)
	}

	@Test("Transport replies keep binary data separate from metadata")
	func binaryBody() throws {
		let body = Data([0, 1, 255])
		let reply = RuntimeHTTPResponse(code: 200, headers: [], body: body)
		let response = try reply.parts()
		#expect(response.body == body)
		#expect(response.header == Data([0, 200, 0, 0, 0, 0, 0, 0]))
	}

	@Test("Two independent permits can be held concurrently", .timeLimit(.minutes(1)))
	func overlap() async throws {
		let admission = RuntimeRequestAdmission(capacity: 2)
		try await admission.withPermit(priority: .browsing) {
			try await admission.withPermit(priority: .playback) {
				#expect(await admission.queuedCount == 0)
			}
		}
	}

	@Test("Library snapshots reject the cumulative budget before loading the package")
	func cumulativeLibraryBudget() async throws {
		let library = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
		try Data(count: RuntimeLimits.library).write(to: library)
		defer { try? FileManager.default.removeItem(at: library) }
		await #expect(throws: RuntimeHostError.self) {
			try await RuntimePackageSnapshot.request(
				kind: RuntimeRequest.Kind(rawValue: "fixture.echo"),
				packagePath: library.path + ".missing",
				libraryPaths: [library.path, library.path, library.path],
				request: Data()
			)
		}
	}
}
