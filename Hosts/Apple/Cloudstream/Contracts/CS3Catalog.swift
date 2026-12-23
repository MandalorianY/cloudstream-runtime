import Foundation

struct CS3LoadResponse<Variant: CS3EpisodeVariant & Sendable>: Decodable {
	let name: String
	let url: String?
	let type: String?
	let mediaKind: String?
	let posterUrl: String?
	let backgroundPosterUrl: String?
	let logoUrl: String?
	let year: Int?
	let plot: String?
	let tags: [String]?
	let durationSeconds: Int?
	let episodeLists: [CS3Episode<Variant>]?
	let normalizedRating: Double?
	let posterHeaders: [String: String]?
	let actors: [RuntimeCastMember]?
	let trailers: [RuntimeTrailer]?
	let showStatus: String?
	let nextAiring: RuntimeAiring?
	let contentRating: String?
	let syncData: [String: String]?
	// SDK wire models may omit this field on older extensions.
	// swiftlint:disable:next discouraged_optional_boolean
	let comingSoon: Bool?
	let seasonNames: [RuntimeSeason]?
	let recommendations: [CS3SearchItem]?
	let standaloneData: String?
	let originalLanguage: String?
	let popularity: Double?
	let voteCount: Int?
	let releaseDate: String?

	private enum CodingKeys: String, CodingKey {
		case name, url, type, posterUrl, backgroundPosterUrl, logoUrl, year, plot, tags, durationSeconds, mediaKind
		case episodeLists = "episodes"
		case normalizedRating, posterHeaders, actors, trailers, showStatus, nextAiring, contentRating
		case standaloneData = "dataUrl"
		case syncData, comingSoon, seasonNames, recommendations
		case originalLanguage, popularity, voteCount, releaseDate
	}
}

struct CS3Episode<Variant: CS3EpisodeVariant & Sendable>: Decodable {
	let data: String
	let name: String?
	let season: Int?
	let episode: Int?
	let displayNumber: Int?
	let description: String?
	let runTime: Int?
	let posterUrl: String?
	let normalizedRating: Double?
	// Keep the v1 raw field typed at the boundary, but display only the canonical timestamp.
	private let date: Double?
	let airDateSeconds: Double?
	let variant: Variant?
}

struct CS3SearchResponse: Decodable {
	let items: [CS3SearchItem]
	let hasNext: Bool
}

struct CS3SearchItem: Decodable {
	let name: String
	let url: String
	let type: String?
	let mediaKind: String?
	let videoFormat: String?
	let quality: String?
	let dubStatus: [String]?
	let episodeCounts: [String: Int]?
	let posterUrl: String?
	let year: Int?
	let normalizedRating: Double?
	let posterHeaders: [String: String]?
	let overview: String?
	let backgroundPosterUrl: String?
	let logoUrl: String?
	let originalLanguage: String?
	let tags: [String]?
	let popularity: Double?
	let voteCount: Int?
	let releaseDate: String?
}

struct CS3HomeResponse<Role: Decodable & Sendable, Layout: Decodable & Sendable>: Decodable {
	let shelves: [HomeShelf]
	struct HomeShelf: Decodable {
		let id: String
		let title: String
		let items: [CS3SearchItem]
		let hasNextPage: Bool
		let discoveryRole: Role?
		let artworkLayout: Layout?
	}
}

struct RuntimeDeferredIdentity: Decodable {
	let deferredIdentity: Bool

	static func matches(_ value: String) -> Bool {
		guard value.first == "{", value.utf8.count <= 64 * 1024, value.contains("\"deferredIdentity\"") else {
			return false
		}
		return (try? JSONDecoder().decode(Self.self, from: Data(value.utf8)))?.deferredIdentity == true
	}
}

/// Current SDK Score stores the fraction in a fixed-point integer from zero to one billion.
protocol CS3EpisodeVariant: RawRepresentable, Decodable, Hashable where RawValue == String {}

struct RuntimePerson: Decodable {
	let name: String
	let image: String?
}

struct RuntimeCastMember: Decodable {
	let actor: RuntimePerson
	let role: String?
	let roleString: String?
	let voiceActor: RuntimePerson?
}

struct RuntimeTrailer: Decodable {
	let extractorUrl: String
	let referer: String?
	let raw: Bool
	let headers: [String: String]?
}

struct RuntimeAiring: Decodable {
	let episode: Int
	let season: Int?
	let unixTime: Double
}

struct RuntimeSeason: Decodable {
	let season: Int
	let name: String?
	let displaySeason: Int?
}

struct CS3HomeUpdate<Page: Decodable>: Decodable {
	let position: UInt8
	let page: Page
}
