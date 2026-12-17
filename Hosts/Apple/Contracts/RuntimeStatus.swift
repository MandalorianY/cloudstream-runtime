enum RuntimeStatus: UInt32, Codable {
	case success = 0
	case invalidPackage = 1
	case integrityMismatch = 2
	case unsupportedCapability = 3
	case unsupportedOperation = 4
	case networkFailure = 5
	case browserFailure = 6
	case providerFailure = 7
	case resourceLimit = 8
	case timeout = 9
	case cancelled = 10
	case internalFailure = 11
	case invalidRequest = 12
}

nonisolated struct RuntimeServices: OptionSet {
	let rawValue: UInt32
	static let http = Self(rawValue: 1)
	static let browser = Self(rawValue: 2)
	static let socket = Self(rawValue: 4)
	static let environment = Self(rawValue: 8)
	static let media = Self(rawValue: 16)
	static let events = Self(rawValue: 32)
	static let all: Self = [.http, .browser, .socket, .environment, .media, .events]
}

struct RuntimeIssue: Decodable {
	enum Code: String, Decodable {
		case invalidPackage
		case integrityMismatch
		case unsupportedCapability
		case unsupportedOperation
		case networkFailure
		case browserFailure
		case providerFailure
		case resourceLimit
		case timeout
		case cancelled
		case internalFailure
		case invalidRequest
	}

	let code: Code
	let capability: String?
	let retryable: Bool
}

nonisolated enum RuntimeReplyLimits {
	static let headerPairs = 512
	static let metadataBytes = 32768
	static let mediaPrefixBytes = 4096
	static let totalBytes = 16_777_216
}
