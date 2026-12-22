import Foundation

extension RuntimeRequest.Kind {
	static var archive: Self {
		Self(rawValue: "cloudstream.archive")
	}
	static var discover: Self {
		Self(rawValue: "cloudstream.discover")
	}
	static var execute: Self {
		Self(rawValue: "cloudstream.execute")
	}
	static var updateRequirements: Self {
		Self(rawValue: "cloudstream.updateRequirements")
	}
	static var inspect: Self {
		Self(rawValue: "cloudstream.inspect")
	}
}
struct CS3Manifest: Equatable, Codable {
	let name: String
	let version: Int
	let pluginClassName: String
	let requiresResources: Bool
}
extension CS3Manifest {
	/// The discovery invocation checks this name against the verified archive.
	static func descriptor(for className: String) -> String {
		"L" + className.replacingOccurrences(of: ".", with: "/") + ";"
	}

	private enum CodingKeys: String, CodingKey { case name, version, pluginClassName, requiresResources }
	init(from decoder: any Decoder) throws {
		let container = try decoder.container(keyedBy: CodingKeys.self)
		name = try container.decode(String.self, forKey: .name)
		version = try container.decode(Int.self, forKey: .version)
		pluginClassName = try container.decode(String.self, forKey: .pluginClassName)
		requiresResources = try container.decodeIfPresent(Bool.self, forKey: .requiresResources) ?? false
	}
}

struct CS3InspectionRequest: Codable {
	let manifest: CS3Manifest
	let fingerprint: String
}
struct CS3ArchiveInspection: Decodable {
	let manifest: CS3Manifest
	let fingerprint: String
	let descriptor: String
}

enum CS3AdapterContract {
	static let identifier = "cloudstream"
	static let schemaVersion = 1
}

/// Adapter v1 uses a normal streams invocation with firstLink set for early resolution.
enum CS3Operation: String, Encodable {
	case discover, describe, sources, home, search, details, seasonDetails, streams, initialStreams, preferences

	var isCatalogOperation: Bool {
		switch self {
		case .search,
		     .details,
		     .seasonDetails,
		     .home: true
		default: false
		}
	}

	var isStream: Bool {
		self == .streams || self == .initialStreams
	}
}

/// The v1 adapter transports detail scope in the page field.
enum CS3DetailScope {
	case metadata
	case season(Int?)

	var page: Int {
		switch self {
		case .metadata: -2
		case let .season(number): number ?? -1
		}
	}
}

/// Payloads are supplied by the consumer without importing any app types.
nonisolated struct RuntimeGuestPlan: Codable {
	let token: String
	let count: Int
}

/// Missing address fields leave the guest's current addresses unchanged.
nonisolated struct CS3SourceOverride: Encodable {
	let key: String?
	let name: String
	let isEnabled: Bool
	let primaryURL: String?
	let backupURLs: [String]?
}

nonisolated struct CS3ProviderSelection: Equatable {
	let index: Int
	let identity: String?

	static let package = Self(index: 0)

	init(index: Int, identity: String? = nil) {
		self.index = index
		self.identity = identity
	}
}

struct CS3Request<Preferences: Encodable, Manifest: Encodable>: Encodable {
	let adapter = CS3AdapterContract.identifier
	let schemaVersion = CS3AdapterContract.schemaVersion
	let pluginClass: String
	let operation: CS3Operation
	let firstLink: Bool
	let reportLinks: Bool
	let guestMedia: String?
	let guestPlan: RuntimeGuestPlan?
	let reportHome: Bool
	let reportDetails: Bool
	let preferredSeason: Int?
	let provider: Int
	let providerIdentity: String?
	let query: String?
	let page: Int
	let sourceOverrides: [CS3SourceOverride]?
	let preferences: Preferences
	let expectedFingerprint: String?
	let discoveryManifest: Manifest?
	let useBundledSDK: Bool
	let executionTimeoutMillis: Int
	let diagnostics: Bool
}

extension CS3Request {
	var hostKind: RuntimeRequest.Kind {
		discoveryManifest == nil ? .execute : .discover
	}

	init(
		pluginClass: String,
		operation: CS3Operation,
		reportEvents: Bool,
		supportsGuestMedia: Bool,
		guestPlan: RuntimeGuestPlan?,
		preferredSeason: Int?,
		provider: CS3ProviderSelection,
		query: String?,
		page: Int,
		sourceOverrides: [CS3SourceOverride]?,
		preferences: Preferences,
		expectedFingerprint: String?,
		discoveryManifest: Manifest?,
		useBundledSDK: Bool,
		executionTimeoutMillis: Int,
		diagnostics: Bool
	) {
		let streams = operation.isStream
		self.init(
			pluginClass: pluginClass,
			operation: streams ? .streams : operation,
			firstLink: operation == .initialStreams,
			reportLinks: streams && reportEvents && guestPlan == nil,
			guestMedia: streams && supportsGuestMedia ? (guestPlan == nil ? "plan" : "serve") : nil,
			guestPlan: streams && supportsGuestMedia ? guestPlan : nil,
			reportHome: operation == .home && reportEvents,
			reportDetails: operation == .details && reportEvents,
			preferredSeason: preferredSeason,
			provider: provider.index,
			providerIdentity: provider.identity,
			query: query,
			page: page,
			sourceOverrides: sourceOverrides,
			preferences: preferences,
			expectedFingerprint: expectedFingerprint,
			discoveryManifest: operation == .discover ? discoveryManifest : nil,
			useBundledSDK: useBundledSDK,
			executionTimeoutMillis: executionTimeoutMillis,
			diagnostics: diagnostics
		)
	}
}

extension RuntimeGuestPlan {
	enum Frame {
		case poll
		case segment(index: Int, bytes: Data, acknowledgement: Data)
	}

	func ordinal(_ index: Int) -> Data? {
		guard (0 ..< count).contains(index), let value = UInt16(exactly: index) else {
			return nil
		}
		return Data([UInt8(value >> 8), UInt8(truncatingIfNeeded: value)])
	}

	func decode(_ data: Data) -> Frame? {
		let prefix = 17
		guard token.utf8.count == prefix - 1, data.first == 0,
		      data.dropFirst().prefix(prefix - 1).elementsEqual(token.utf8) else {
			return nil
		}
		if data.count == prefix {
			return .poll
		}
		let body = data.dropFirst(prefix)
		guard (3 ... (2 + 2 * 1024 * 1024)).contains(body.count) else {
			return nil
		}
		let index = body.prefix(2).reduce(0) { $0 * 256 + Int($1) }
		guard let acknowledgement = ordinal(index) else {
			return nil
		}
		return .segment(index: index, bytes: body.dropFirst(2), acknowledgement: acknowledgement)
	}
}
