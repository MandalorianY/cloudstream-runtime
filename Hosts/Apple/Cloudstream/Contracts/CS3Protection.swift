import Foundation

struct CS3Protection<Presentation: Decodable & Sendable> {
	let uuid: String
	let kid: String?
	let key: String?
	let kty: String?
	let licenseURL: String?
	let keyRequestParameters: [String: String]
	var presentations: [Presentation] = []
}

extension CS3Protection {
	private enum Field: String, CodingKey {
		case kid, key, kty, licenseUrl, uuid, keyRequestParameters, presentations
	}

	init?(runtime decoder: any Decoder) throws {
		let fields = try decoder.container(keyedBy: Field.self)
		guard fields.allKeys.contains(where: { (try? fields.decodeNil(forKey: $0)) == false }) else {
			return nil
		}
		func string(_ field: Field) -> String? {
			try? fields.decode(String.self, forKey: field)
		}
		self.init(
			uuid: string(.uuid) ?? "",
			kid: string(.kid),
			key: string(.key),
			kty: string(.kty),
			licenseURL: string(.licenseUrl),
			keyRequestParameters: (try? fields.decode([String: String].self, forKey: .keyRequestParameters)) ?? [:],
			presentations: (try? fields.decode([Presentation].self, forKey: .presentations)) ?? []
		)
	}
}
