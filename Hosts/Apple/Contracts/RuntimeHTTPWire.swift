import Foundation

nonisolated struct RuntimeNetworkRequest {
	let url: String
	let method: String
	var headers: [[String]]
	let body: Data?
	let connectTimeoutMillis: UInt32?
	let readTimeoutMillis: UInt32?
	let followRedirects: Bool
	let useCaches: Bool
	let poolEpoch: UInt32
	let proxy: RuntimeProxyRoute?
	let clientIdentity: [Data]
}

nonisolated struct RuntimeHTTPResponse {
	struct Redirect {
		let url: String
		let method: String
		let headerNames: [String]
	}
	var redirect: Redirect?
	let code: Int
	let headers: [[String]]
	var body: Data?
	var mediaPrefix: Data?

	/// Fixed-width network-order fields. Never include the body in the metadata.
	func parts() throws -> RuntimeTransportReply {
		var data = Data()
		func number(_ value: Int) throws {
			guard let field = UInt16(exactly: value) else {
				throw RuntimeHostError.tooLarge
			}
			data.append(UInt8(field >> 8))
			data.append(UInt8(truncatingIfNeeded: field))
		}
		func text(_ value: String) throws {
			try number(value.utf8.count)
			guard data.count + value.utf8.count <= RuntimeReplyLimits.metadataBytes else {
				throw RuntimeHostError.tooLarge
			}
			data.append(contentsOf: value.utf8)
		}
		guard headers.count <= RuntimeReplyLimits.headerPairs,
		      (mediaPrefix?.count ?? 0) <= RuntimeReplyLimits.mediaPrefixBytes else {
			throw RuntimeHostError.tooLarge
		}
		try number(code)
		try number(headers.count)
		for pair in headers {
			guard pair.count == 2 else {
				throw RuntimeHostError.unavailable
			}
			try text(pair[0])
			try text(pair[1])
		}
		try number(redirect == nil ? 0 : 1)
		if let redirect {
			guard redirect.headerNames.count <= RuntimeReplyLimits.headerPairs else {
				throw RuntimeHostError.tooLarge
			}
			try text(redirect.url)
			try text(redirect.method)
			try number(redirect.headerNames.count)
			for name in redirect.headerNames {
				try text(name)
			}
		}
		try number(mediaPrefix?.count ?? 0)
		if let mediaPrefix {
			data.append(mediaPrefix)
		}
		guard data.count <= RuntimeReplyLimits.metadataBytes,
		      (body?.count ?? 0) <= RuntimeReplyLimits.totalBytes - data.count else {
			throw RuntimeHostError.tooLarge
		}
		return RuntimeTransportReply(header: data, body: body)
	}
}

nonisolated struct RuntimeTransportReply {
	let header: Data
	var body: Data?
	static let unavailable = Self(header: Data())
}

nonisolated struct RuntimeProxyRoute: Codable {
	enum Kind: String, Codable {
		case http, socks5
	}
	let kind: Kind
	let host: String
	let port: UInt16
}

nonisolated struct SocketEnvelope: Decodable {
	let capability: String
	let version: Int
	let command: Command
	struct Command: Decodable {
		let operation: String

		var id: UUID?
		var waitMillis: Int?
		var url: URL?
		var headers: [[String]]?
		var text: String?
		var bytes: Data?
		var code: Int?
	}
}

nonisolated extension SocketEnvelope.Command {
	enum CodingKeys: String, CodingKey { case operation = "op", waitMillis, id, url, headers, text, bytes, code }
}

nonisolated extension RuntimeNetworkRequest {
	static func validIdentityCount(_ count: Int) -> Bool {
		count == 0 || (2 ... RuntimeLimits.identityParts).contains(count)
	}

	/// Both native callbacks and isolated helpers carry bounded binary parts.
	static func identitySize(_ parts: [Data]) -> Int? {
		guard validIdentityCount(parts.count) else {
			return nil
		}
		var total = 0
		for part in parts {
			guard (1 ... RuntimeLimits.identityPartBytes).contains(part.count) else {
				return nil
			}
			total += part.count
		}
		return total <= RuntimeLimits.identityBytes ? total : nil
	}
}

nonisolated struct RuntimeSocketEvent: Codable {
	let kind: String
	var id: UUID?
	var text: String?
	var bytes: Data?
	var code: Int?
	var headers: [[String]]?
}
