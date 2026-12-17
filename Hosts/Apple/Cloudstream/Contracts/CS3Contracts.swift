import Foundation

extension RuntimeHelperRequest.Kind {
	static var archive: Self {
		Self(rawValue: "cloudstream.archive")
	}
	static var discover: Self {
		Self(rawValue: "cloudstream.discover")
	}
	static var execute: Self {
		Self(rawValue: "cloudstream.execute")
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

	func encode(to encoder: any Encoder) throws {
		var value = encoder.singleValueContainer()
		try value.encode(self == .initialStreams ? Self.streams.rawValue : rawValue)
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

struct CS3Request<Sources: Encodable, Preferences: Encodable, Manifest: Encodable>: Encodable {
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
	let query: String?
	let page: Int
	let sourceOverrides: Sources?
	let preferences: Preferences
	let expectedFingerprint: String?
	let discoveryManifest: Manifest?
	let useBundledSDK: Bool
	let executionTimeoutMillis: Int
	let diagnostics: Bool
}
