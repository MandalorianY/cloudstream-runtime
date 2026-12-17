struct CS3PlaybackCapabilities: Codable {
	let version: Int
	let formats: [String]
	let videoCodecs: [String]
	let audioCodecs: [String]
	let subtitleFormats: [String]
	let protectionSystems: [String]
	let externalAudio: Bool
	let adaptiveStreaming: Bool
	let resourceHeaders: Bool
	let guestMedia: Bool
}

enum CS3PlaybackDecision: String, Codable {
	case supported
	case unsupportedFormat
	case unsupportedCodec
	case unsupportedProtection
	case missingCapability
	case requiresInspection
}
