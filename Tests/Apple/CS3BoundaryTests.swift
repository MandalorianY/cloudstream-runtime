import Foundation
import Testing

struct CS3BoundaryTests {
	@Test("Guest frames validate the whole token, ordinal and segment bounds")
	func frames() throws {
		let plan = RuntimeGuestPlan(token: String(repeating: "a", count: 16), count: 258)
		let poll = Data([0]) + Data(plan.token.utf8)
		guard case .poll = plan.decode(poll) else {
			Issue.record("Missing poll")
			return
		}
		let ordinal = try #require(plan.ordinal(256))
		#expect(ordinal == Data([1, 0]))
		let segment = poll + ordinal
		#expect(plan.decode(segment) == nil)
		#expect(plan.decode(poll + Data([1, 2, 1])) == nil)
		#expect(plan.decode(Data(repeating: 0, count: 17)) == nil)
		let full = segment + Data(repeating: 1, count: 2 * 1024 * 1024)
		guard case let .segment(index, bytes, acknowledgement) = plan.decode(full) else {
			Issue.record("Valid segment rejected")
			return
		}
		#expect(index == 256 && bytes.count == 2 * 1024 * 1024)
		#expect(acknowledgement == ordinal)
		#expect(plan.decode(full + Data([0])) == nil)
	}

	@Test("CS3 stream modes cannot leak into other requests")
	func modes() {
		let plan = RuntimeGuestPlan(token: String(repeating: "a", count: 16), count: 2)
		func request(
			_ operation: CS3Operation,
			serving: Bool = false,
			sources: [CS3SourceOverride]? = nil,
			provider: CS3ProviderSelection = .package
		) -> CS3Request<String, String> {
			CS3Request(
				pluginClass: CS3Manifest.descriptor(for: "fixture.Plugin"),
				operation: operation,
				reportEvents: true,
				supportsGuestMedia: true,
				guestPlan: serving ? plan : nil,
				preferredSeason: nil,
				provider: provider,
				query: nil,
				page: 1,
				sourceOverrides: sources,
				preferences: "",
				expectedFingerprint: nil,
				discoveryManifest: "fixture",
				useBundledSDK: false,
				executionTimeoutMillis: 1000,
				diagnostics: false
			)
		}
		let first = request(.initialStreams)
		#expect(first.operation == .streams && first.firstLink && first.reportLinks)
		#expect(first.guestMedia == "plan" && first.discoveryManifest == nil)
		let serving = request(.streams, serving: true)
		#expect(serving.guestMedia == "serve" && !serving.reportLinks)
		#expect(request(.discover).discoveryManifest == "fixture")
		#expect(request(.home).reportHome && request(.home).guestMedia == nil)
		#expect(request(.details).reportDetails && !request(.details).reportLinks)
		#expect(request(.preferences).pluginClass == "Lfixture/Plugin;")
		#expect(request(.discover).providerIdentity == nil)
		let edits = [
			CS3SourceOverride(key: "first", name: "First", isEnabled: false, primaryURL: nil, backupURLs: nil),
			CS3SourceOverride(key: "second", name: "Second", isEnabled: true, primaryURL: nil, backupURLs: [])
		]
		let provider = CS3ProviderSelection(index: 2, identity: #"["Fixture",0]"#)
		let data = try? JSONEncoder().encode(request(.sources, sources: edits, provider: provider))
		let wire = data.flatMap { try? JSONSerialization.jsonObject(with: $0) } as? [String: Any]
		#expect(wire?["provider"] as? Int == provider.index)
		#expect(wire?["providerIdentity"] as? String == provider.identity)
		let sources = wire?["sourceOverrides"] as? [[String: Any]]
		#expect(sources?.count == 2)
		#expect(sources?.first?["primaryURL"] == nil && sources?.first?["backupURLs"] == nil)
		#expect(sources?.last?["backupURLs"] as? [String] == [])
	}

	@Test("Replays retain the initial preferences and count only earlier actions")
	func replay() throws {
		var replay = CS3SettingsReplay<String, String>(preferences: "original")
		_ = try replay.append(["a", "b"])
		let query = try replay.append(["c"])
		let json = try JSONSerialization.jsonObject(with: Data(query.utf8)) as? [String: Any]
		let interaction = try #require(json?["interaction"] as? [String: Any])
		#expect(interaction["previousActionCount"] as? Int == 2)
		#expect(interaction["actions"] as? [String] == ["a", "b", "c"])
		#expect(interaction["preferences"] as? String == "original")
	}
}
