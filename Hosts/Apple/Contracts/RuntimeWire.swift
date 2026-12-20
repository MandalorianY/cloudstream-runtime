import Foundation

enum RuntimeRequestPriority: CaseIterable {
	case background
	case browsing
	case playback
}

/// Host packet limits; portable invocation sizes are generated from the native contract.
extension RuntimeLimits {
	static let operation = 128
	// The isolated helper can receive eight callbacks in one invocation.
	static let callbackBody = 768 * 1024
	static let inProcessHTTPBody = 4 * 1024 * 1024
	static let executionTimeout = 180_000
}
struct RuntimeRequest {
	static let cancel = Self(kind: Kind(rawValue: "runtime.cancel"), package: Data(), libraries: [], request: Data())
	static let shutdown = Self(
		kind: Kind(rawValue: "runtime.shutdown"),
		package: Data(),
		libraries: [],
		request: Data()
	)

	let version: Int
	let fingerprint: String?
	let storageIdentity: String?
	let executionTimeoutMillis: Int?
	init(
		kind: Kind,
		package: Data,
		libraries: [Data],
		request: Data,
		version: Int = 1,
		fingerprint: String? = nil,
		storageIdentity: String? = nil,
		executionTimeoutMillis: Int? = nil
	) {
		self.kind = kind
		self.package = package
		self.libraries = libraries
		self.request = request
		self.version = version
		self.fingerprint = fingerprint
		self.storageIdentity = storageIdentity
		self.executionTimeoutMillis = executionTimeoutMillis
	}
	struct Kind: RawRepresentable, Equatable {
		let rawValue: String
	}
	let kind: Kind
	let package: Data
	let libraries: [Data]
	let request: Data
	var isBounded: Bool {
		version == 1 && (fingerprint?.utf8.count ?? 0) <= 64 && (storageIdentity?.utf8.count ?? 0) <= 4096 &&
			storageIdentity?.contains("\0") != true &&
			(executionTimeoutMillis.map { (1000 ... RuntimeLimits.executionTimeout).contains($0) } ?? true)
			&& kind.rawValue.utf8.count <= RuntimeLimits.operation
			&& package.count <= RuntimeLimits.package && request.count <= RuntimeLimits.request
			&& libraries.count <= RuntimeLimits.libraryCount && libraries
			.allSatisfy { $0.count <= RuntimeLimits.library }
			&& libraries.reduce(0) { $0 + $1.count } <= RuntimeLimits.libraries
	}
}
struct RuntimeReply: Codable {
	enum Failure: String, Codable,
		Error { case invalidArchive, unsupportedArchive, tooLarge, invalidManifest, unavailable }
	let data: Data
	let failure: Failure?
	let processID: Int32
	var peakPhysicalFootprint: UInt64?
	var stateChanged = false
}
