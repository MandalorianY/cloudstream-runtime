import Foundation

struct CS3Link<Presentation: Decodable & Sendable>: Decodable {
	let deliveryID: String
	let wireFormat: String
	struct Audio: Decodable {
		let deliveryID: String
		let url: String
		let headers: [String: String]?
	}
	let audioTracks: [Audio]
	let source: String?
	let extractorData: String?
	let name: String
	let url: String
	let quality: Int?
	let type: String?
	var headers: [String: String]?
	let guestPlaylists: [String: String]?
	let guestMedia: RuntimeGuestPlan?
	var wireProtection: CS3Protection<Presentation>?
	var requiresDRM: Bool {
		wireProtection != nil
	}

	private enum CodingKeys: String, CodingKey {
		case deliveryID, format
		case extractorData, audioTracks, source, name, url, quality, type, headers, guestPlaylists, guestMedia
	}

	init(from decoder: any Decoder) throws {
		let fields = try decoder.container(keyedBy: CodingKeys.self)
		deliveryID = try fields.decode(String.self, forKey: .deliveryID)
		wireFormat = try fields.decode(String.self, forKey: .format)
		extractorData = try fields.decodeIfPresent(String.self, forKey: .extractorData)
		source = try fields.decodeIfPresent(String.self, forKey: .source)
		name = try fields.decode(String.self, forKey: .name)
		url = try fields.decode(String.self, forKey: .url)
		quality = try fields.decodeIfPresent(Int.self, forKey: .quality)
		type = try fields.decodeIfPresent(String.self, forKey: .type)
		audioTracks = try fields.decodeIfPresent(CallbackBatch<Audio>.self, forKey: .audioTracks)?.values ?? []
		headers = try fields.decodeIfPresent([String: String].self, forKey: .headers)
		guestPlaylists = try fields.decodeIfPresent([String: String].self, forKey: .guestPlaylists)
		guestMedia = try fields.decodeIfPresent(RuntimeGuestPlan.self, forKey: .guestMedia)
		wireProtection = try CS3Protection(runtime: decoder)
	}
}

struct RuntimeSubtitle: Decodable {
	let lang: String
	let url: String
	let langTag: String?
	let resolvedSource: String?
	let headers: [String: String]?
}

/// Each SDK callback is independent. A malformed entry cannot erase healthy
/// siblings, and an entirely corrupt nonempty batch is never a successful miss.
struct CallbackBatch<Item: Decodable>: Decodable {
	let values: [Item]

	init(from decoder: any Decoder) throws {
		var batch = try decoder.unkeyedContainer()
		var items: [Item] = []
		while !batch.isAtEnd {
			let entry = try batch.superDecoder()
			if let item = try? Item(from: entry) {
				items.append(item)
			}
		}
		if batch.currentIndex > 0, items.isEmpty {
			throw DecodingError.dataCorruptedError(in: batch, debugDescription: "Invalid SDK callback batch")
		}
		values = items
	}
}

struct CS3StreamResponse<Presentation: Decodable & Sendable>: Decodable {
	typealias RuntimeLink = CS3Link<Presentation>
	var links: [RuntimeLink]
	let subtitles: [RuntimeSubtitle]
}

extension CS3StreamResponse {
	private enum Field: String, CodingKey { case links, subtitles }

	init(from decoder: any Decoder) throws {
		let fields = try decoder.container(keyedBy: Field.self)
		let items = try fields.decode(CallbackBatch<RuntimeLink>.self, forKey: .links)
		let captions = try? fields.decode(CallbackBatch<RuntimeSubtitle>.self, forKey: .subtitles)
		self.init(links: items.values, subtitles: captions?.values ?? [])
	}
}
