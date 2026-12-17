import Foundation

struct RuntimeEnvelope<Value: Decodable & Sendable>: Decodable {
	let value: Value?
	let error: String?
	let issue: RuntimeIssue?
}

struct CS3ProviderDescriptor<Source: Decodable & Sendable>: Decodable {
	let name: String
	let identity: String
	let language: String
	let supportsHome: Bool
	let supportsSearch: Bool
	let supportedKinds: [String]
	let sources: [Source]
	let supportsScopedDetails: Bool

	private enum CodingKeys: String, CodingKey {
		case name, identity, language, supportsHome, supportsSearch, supportedKinds, sources, supportsScopedDetails
	}

	init(from decoder: any Decoder) throws {
		let values = try decoder.container(keyedBy: CodingKeys.self)
		name = try values.decode(String.self, forKey: .name)
		identity = try values.decode(String.self, forKey: .identity)
		language = try values.decode(String.self, forKey: .language)
		supportsHome = try values.decode(Bool.self, forKey: .supportsHome)
		supportsSearch = try values.decode(Bool.self, forKey: .supportsSearch)
		supportedKinds = try values.decode([String].self, forKey: .supportedKinds)
		sources = try values.decode([Source].self, forKey: .sources)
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
