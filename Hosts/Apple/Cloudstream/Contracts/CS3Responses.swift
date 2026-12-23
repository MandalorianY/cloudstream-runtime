import Foundation

struct RuntimeEnvelope<Value: Decodable & Sendable>: Decodable {
	let value: Value?
	let error: String?
	let issue: RuntimeIssue?
	let failure: String?
}

nonisolated struct CS3SourceDescriptor: Decodable {
	let key: String
	let name: String
	let isEnabled: Bool
	let primaryURL: String?
	let backupURLs: [String]?
	// Older adapters may omit these flags; defaults are set when mapping the response.
	// swiftlint:disable:next discouraged_optional_boolean
	let supportsBackupURLs: Bool?
	let maximumBackupURLs: Int?
	// swiftlint:disable:next discouraged_optional_boolean
	let isRegisteredProvider: Bool?
}

struct CS3ProviderDescriptor: Decodable {
	let name: String
	let identity: String
	let language: String
	let supportsHome: Bool
	let supportsSearch: Bool
	let supportedKinds: [String]
	let sources: [CS3SourceDescriptor]
	let supportsScopedDetails: Bool
	let supportsDownloads: Bool

	private enum CodingKeys: String, CodingKey {
		case name, identity, language, supportsHome, supportsSearch, supportedKinds, sources, supportsScopedDetails
		case supportsDownloads
	}

	init(from decoder: any Decoder) throws {
		let values = try decoder.container(keyedBy: CodingKeys.self)
		name = try values.decode(String.self, forKey: .name)
		identity = try values.decode(String.self, forKey: .identity)
		language = try values.decode(String.self, forKey: .language)
		supportsHome = try values.decode(Bool.self, forKey: .supportsHome)
		supportsSearch = try values.decode(Bool.self, forKey: .supportsSearch)
		supportedKinds = try values.decode([String].self, forKey: .supportedKinds)
		sources = try values.decode([CS3SourceDescriptor].self, forKey: .sources)
		supportsDownloads = try values.decodeIfPresent(Bool.self, forKey: .supportsDownloads) ?? true
		supportsScopedDetails = try values.decodeIfPresent(Bool.self, forKey: .supportsScopedDetails) ?? false
	}
}

struct CS3ProviderName: Decodable { let name: String }

struct CS3PreferenceCapture<Files: Decodable>: Decodable {
	let error: String?
	let issue: RuntimeIssue?
	let preferences: Files?
	let diagnostics: [String]?
}

struct CS3Event<Payload: Decodable>: Decodable {
	let runtimeEvent: Payload
}

/// Intercepts adapter events before requests reach the network or browser.
nonisolated struct CS3Events: RuntimeHTTPBroker {
	var availableServices: RuntimeServices {
		network.availableServices.union(.events)
	}
	let network: any RuntimeHTTPBroker
	let deliver: @Sendable (Data) -> Void

	init(network: any RuntimeHTTPBroker, deliver: @escaping @Sendable (Data) -> Void) {
		self.network = network
		self.deliver = deliver
	}

	init<Payload: Decodable & Sendable>(
		network: any RuntimeHTTPBroker,
		receive: @escaping @Sendable (Payload) -> Void
	) {
		self.init(network: network, deliver: { data in
			if let event = try? JSONDecoder().decode(CS3Event<Payload>.self, from: data) {
				receive(event.runtimeEvent)
			}
		})
	}

	func submit(_ input: RuntimeTransportInput, finish: @escaping RuntimeTransportCompletion) {
		guard case let .event(data) = input else {
			return network.submit(input, finish: finish)
		}
		deliver(data)
		finish(.unavailable)
	}

	func cancel() {
		network.cancel()
	}
}

struct CS3SettingsResult<
	Setting: Decodable & Sendable,
	Node: Decodable & Sendable,
	Files: Decodable & Sendable
>: Decodable {
	struct Interface: Decodable {
		let root: Node
		let preferences: Files
	}

	let settings: [Setting]
	let interface: Interface?
	let requiresAndroidInterface: Bool
	let restartRequired: Bool
}

struct CS3SettingsReplay<Files: Encodable, Action: Encodable>: Encodable {
	let preferences: Files
	private var actions: [Action] = []
	private var previousActionCount = 0

	init(preferences: Files) {
		self.preferences = preferences
	}

	static func edits(_ value: some Encodable) throws -> String {
		let data = try JSONEncoder().encode(value)
		guard let text = String(bytes: data, encoding: .utf8) else {
			throw EncodingError.invalidValue(
				value,
				EncodingError.Context(codingPath: [], debugDescription: "Invalid settings JSON")
			)
		}
		return text
	}

	mutating func append(_ batch: [Action]) throws -> String {
		previousActionCount = actions.count
		actions.append(contentsOf: batch)
		return try Self.edits(["interaction": self])
	}
}

nonisolated struct CS3GuestBroker: RuntimeHTTPBroker {
	var availableServices: RuntimeServices {
		network.availableServices.union(.media)
	}
	let network: any RuntimeHTTPBroker
	let reply: @Sendable (Data) async -> Data
	let interrupt: @Sendable () -> Void

	func submit(_ input: RuntimeTransportInput, finish: @escaping RuntimeTransportCompletion) {
		guard case let .command(data) = input, data.first == 0 else {
			return network.submit(input, finish: finish)
		}
		Task {
			await finish(RuntimeTransportReply(header: reply(data)))
		}
	}

	func cancel() {
		interrupt()
		network.cancel()
	}
}
