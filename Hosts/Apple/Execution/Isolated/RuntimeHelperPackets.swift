import Foundation
import XPC

/// Validate untrusted helper data before exposing it to Foundation or decoding JSON.
enum RuntimeHelperPackets {
	enum Kind: Int64 { case http = 1, completed, httpResponse }
	// XPC v3 requires explicit HTTP identity framing. The generic request stays v1.
	private static let requestVersion: Int64 = 3
	private static let failures: [RuntimeReply.Failure] = [
		.invalidArchive,
		.unsupportedArchive,
		.tooLarge,
		.invalidManifest,
		.unavailable
	]
	static func kind(_ packet: XPCDictionary) -> Kind? {
		guard let value: Int64 = packet["kind"] else {
			return nil
		}
		return Kind(rawValue: value)
	}
	static func submission(_ input: RuntimeTransportInput) throws -> XPCDictionary {
		var result: XPCDictionary
		switch input {
		case .cancelOutstanding:
			result = packet(kind: .http, data: Data())
			result["type"] = Int64(4)

		case let .event(data):
			guard data.count <= 512 * 1024 else {
				throw RuntimeHostError.tooLarge
			}
			result = packet(kind: .http, data: data)
			result["type"] = Int64(1)

		case let .command(data):
			guard data.count <= (data.first == 0 ? 2_097_171 : 524_288) else {
				throw RuntimeHostError.tooLarge
			}
			result = packet(kind: .http, data: data)
			result["type"] = Int64(2)

		case let .http(request):
			guard let identitySize = RuntimeNetworkRequest.identitySize(request.clientIdentity),
			      request.headers.count <= 128,
			      request.headers.allSatisfy({ $0.count == 2 }) else {
				throw RuntimeHostError.tooLarge
			}
			let fields = [request.url, request.method, request.proxy?.kind.rawValue ?? "", request.proxy?.host ?? ""] +
				request.headers.flatMap(\.self)
			guard fields.reduce(request.body?.count ?? 0, { $0 + $1.utf8.count }) <= RuntimeLimits
				.httpRequestBytes - identitySize
			else {
				throw RuntimeHostError.tooLarge
			}
			result = packet(kind: .http, data: request.body ?? Data())
			result["type"] = Int64(3)
			result["present"] = request.body != nil
			result["port"] = Int64(request.proxy?.port ?? 0)
			result["connect"] = request.connectTimeoutMillis.map(Int64.init) ?? -1
			result["read"] = request.readTimeoutMillis.map(Int64.init) ?? -1
			result["follow"] = request.followRedirects
			result["cache"] = request.useCaches
			result["poolEpoch"] = Int64(request.poolEpoch)
			result.withUnsafeUnderlyingDictionary { dictionary in
				let identity = xpc_array_create(nil, 0)
				for part in request.clientIdentity {
					part.withUnsafeBytes { bytes in
						xpc_array_set_data(identity, XPC_ARRAY_APPEND, bytes.baseAddress, bytes.count)
					}
				}
				xpc_dictionary_set_value(dictionary, "clientIdentity", identity)
				let values = xpc_array_create(nil, 0)
				for field in fields {
					Data(field.utf8).withUnsafeBytes { bytes in
						xpc_array_set_data(values, XPC_ARRAY_APPEND, bytes.baseAddress, bytes.count)
					}
				}
				xpc_dictionary_set_value(dictionary, "fields", values)
			}
		}
		return result
	}

	static func submission(_ packet: XPCDictionary) -> RuntimeTransportInput? {
		guard kind(packet) == .http, let type: Int64 = packet["type"] else {
			return nil
		}
		switch type {
		case 1: return bytes(packet, maximum: 524_288).map(RuntimeTransportInput.event)

		case 2:
			guard let data = bytes(packet, maximum: 2_097_171),
			      data.count <= 524_288 || data.first == 0 else {
				return nil
			}
			return .command(data)

		case 4: return .cancelOutstanding

		case 3: return requestFields(packet).map(RuntimeTransportInput.http)

		default: return nil
		}
	}

	private static func requestFields(_ packet: XPCDictionary) -> RuntimeNetworkRequest? {
		guard let data = bytes(packet, maximum: RuntimeLimits.httpRequestBytes, maximumFields: 13),
		      let present: Bool = packet["present"], present || data.isEmpty,
		      let connect: Int64 = packet["connect"], (-1 ... Int64(UInt32.max)).contains(connect),
		      let read: Int64 = packet["read"], (-1 ... Int64(UInt32.max)).contains(read),
		      let follow: Bool = packet["follow"], let cache: Bool = packet["cache"],
		      let epoch: Int64 = packet["poolEpoch"], let poolEpoch = UInt32(exactly: epoch),
		      let port: Int64 = packet["port"] else {
			return nil
		}
		return packet.withUnsafeUnderlyingDictionary { dictionary in
			guard let fields = xpc_dictionary_get_value(dictionary, "fields"),
			      xpc_get_type(fields) == XPC_TYPE_ARRAY else {
				return nil
			}
			let count = xpc_array_get_count(fields)
			guard (4 ... 260).contains(count), count.isMultiple(of: 2) else {
				return nil
			}
			var remaining = RuntimeLimits.httpRequestBytes - data.count
			guard let identity = identityParts(dictionary, remaining: &remaining) else {
				return nil
			}
			var values = [String]()
			for index in 0 ..< count {
				guard let field = bytes(xpc_array_get_value(fields, index), maximum: remaining),
				      let text = String(data: field, encoding: .utf8) else {
					return nil
				}
				remaining -= field.count
				values.append(text)
			}
			var proxy: RuntimeProxyRoute?
			if !values[2].isEmpty || !values[3].isEmpty || port != 0 {
				guard let kind = RuntimeProxyRoute.Kind(rawValue: values[2]), let number = UInt16(exactly: port),
				      number > 0 else {
					return nil
				}
				proxy = RuntimeProxyRoute(kind: kind, host: values[3], port: number)
			}
			return RuntimeNetworkRequest(
				url: values[0],
				method: values[1],
				headers: stride(from: 4, to: count, by: 2).map { [values[$0], values[$0 + 1]] },
				body: present
					? data
					: nil,
				connectTimeoutMillis: UInt32(exactly: connect),
				readTimeoutMillis: UInt32(exactly: read),
				followRedirects: follow,
				useCaches: cache,
				poolEpoch: poolEpoch,
				proxy: proxy,
				clientIdentity: identity
			)
		}
	}

	private static func identityParts(_ dictionary: xpc_object_t, remaining: inout Int) -> [Data]? {
		guard let parts = xpc_dictionary_get_value(dictionary, "clientIdentity"),
		      xpc_get_type(parts) == XPC_TYPE_ARRAY,
		      RuntimeNetworkRequest.validIdentityCount(xpc_array_get_count(parts)) else {
			return nil
		}
		var budget = min(remaining, RuntimeLimits.identityBytes)
		var identity = [Data]()
		for index in 0 ..< xpc_array_get_count(parts) {
			guard let part = bytes(
				xpc_array_get_value(parts, index),
				maximum: min(budget, RuntimeLimits.identityPartBytes)
			), !part.isEmpty else {
				return nil
			}
			budget -= part.count
			remaining -= part.count
			identity.append(part)
		}
		return identity
	}

	static func httpResponse(_ reply: RuntimeTransportReply) -> XPCDictionary {
		guard reply.header.count <= 1024 * 1024,
		      (reply.body?.count ?? 0) <= RuntimeLimits.callbackBody else {
			return packet(kind: .httpResponse, data: Data())
		}
		let result = packet(kind: .httpResponse, data: reply.header)
		if let body = reply.body {
			result.withUnsafeUnderlyingDictionary { write(body, into: $0, key: "body") }
		}
		return result
	}

	static func transportReply(_ packet: XPCDictionary, permits: (Int) -> Bool) -> RuntimeTransportReply {
		guard kind(packet) == .httpResponse,
		      let header = bytes(packet, maximum: 1024 * 1024) else {
			return .unavailable
		}
		return packet.withUnsafeUnderlyingDictionary { dictionary in
			guard let value = xpc_dictionary_get_value(dictionary, "body") else {
				return RuntimeTransportReply(header: header)
			}
			guard xpc_get_type(value) == XPC_TYPE_DATA,
			      xpc_data_get_length(value) <= RuntimeLimits.callbackBody,
			      permits(xpc_data_get_length(value)),
			      let body = bytes(value, maximum: RuntimeLimits.callbackBody) else {
				return .unavailable
			}
			return RuntimeTransportReply(header: header, body: body)
		}
	}
	static func request(_ request: RuntimeRequest, availableServices: RuntimeServices = []) -> XPCDictionary {
		var packet = XPCDictionary()
		packet["operation"] = request.kind.rawValue
		packet["version"] = request.version == 1 ? requestVersion : 0
		packet["services"] = UInt64(availableServices.rawValue)
		if let digest = request.fingerprint {
			packet["digest"] = digest
		}
		if let identity = request.storageIdentity {
			packet["identity"] = identity
		}
		if let timeout = request.executionTimeoutMillis {
			packet["timeout"] = Int64(timeout)
		}
		packet.withUnsafeUnderlyingDictionary { dictionary in
			write(request.package, into: dictionary, key: "package")
			write(request.request, into: dictionary, key: "request")
			let libraries = xpc_array_create(nil, 0)
			for library in request.libraries {
				library.withUnsafeBytes { bytes in
					xpc_array_set_data(libraries, XPC_ARRAY_APPEND, bytes.baseAddress, bytes.count)
				}
			}
			xpc_dictionary_set_value(dictionary, "libraries", libraries)
		}
		return packet
	}
	static func request(_ packet: XPCDictionary) -> (invocation: RuntimeRequest, availableServices: RuntimeServices)? {
		packet.withUnsafeUnderlyingDictionary { dictionary in
			for (key, limit) in [("digest", 64), ("identity", 4096)] {
				if let field = xpc_dictionary_get_value(dictionary, key) {
					guard xpc_get_type(field) == XPC_TYPE_STRING, xpc_string_get_length(field) <= limit,
					      (packet[key] as String?) != nil else {
						return nil
					}
				}
			}
			guard xpc_dictionary_get_count(dictionary) <= 9,
			      let operation = xpc_dictionary_get_value(dictionary, "operation"),
			      xpc_get_type(operation) == XPC_TYPE_STRING,
			      xpc_string_get_length(operation) <= RuntimeLimits.operation,
			      let kind: String = packet["operation"],
			      let version: Int64 = packet["version"], version == requestVersion,
			      let bits: UInt64 = packet["services"], let services = UInt32(exactly: bits),
			      services & ~RuntimeServices.all.rawValue == 0,
			      let libraries = xpc_dictionary_get_value(dictionary, "libraries"),
			      xpc_get_type(libraries) == XPC_TYPE_ARRAY,
			      xpc_array_get_count(libraries) <= RuntimeLimits.libraryCount else {
				return nil
			}
			let packageObject = xpc_dictionary_get_value(dictionary, "package")
			let requestObject = xpc_dictionary_get_value(dictionary, "request")
			guard let package = bytes(packageObject, maximum: RuntimeLimits.package),
			      let request = bytes(requestObject, maximum: RuntimeLimits.request) else {
				return nil
			}
			var data: [Data] = []
			var remaining = RuntimeLimits.libraries
			for index in 0 ..< xpc_array_get_count(libraries) {
				guard let library = bytes(
					xpc_array_get_value(libraries, index),
					maximum: min(remaining, RuntimeLimits.library)
				) else {
					return nil
				}
				remaining -= library.count
				data.append(library)
			}
			let timeout: Int? = packet["timeout"]
			if timeout == nil, xpc_dictionary_get_value(dictionary, "timeout") != nil {
				return nil
			}
			let value = RuntimeRequest(
				kind: RuntimeRequest.Kind(rawValue: kind),
				package: package,
				libraries: data,
				request: request,
				fingerprint: packet["digest"],
				storageIdentity: packet["identity"],
				executionTimeoutMillis: timeout
			)
			return value.isBounded ? (value, RuntimeServices(rawValue: services)) : nil
		}
	}
	static func accepted(_ accepted: Bool, processID: Int32) -> XPCDictionary {
		var packet = XPCDictionary()
		packet["accepted"] = accepted
		packet["pid"] = processID
		return packet
	}
	static func completed(_ reply: RuntimeReply) -> XPCDictionary {
		var packet = packet(kind: .completed, data: reply.data)
		packet["pid"] = reply.processID
		packet["changed"] = reply.stateChanged
		if let peak = reply.peakPhysicalFootprint {
			packet["peak"] = peak
		}
		packet["failure"] = Int64(reply.failure.flatMap { failures.firstIndex(of: $0).map { $0 + 1 } } ?? 0)
		return packet
	}
	static func reply(_ packet: XPCDictionary) -> RuntimeReply? {
		guard kind(packet) == .completed, let pid: Int32 = packet["pid"], pid > 0,
		      let failure: Int64 = packet["failure"], (0 ... Int64(failures.count)).contains(failure),
		      let changed: Bool = packet["changed"],
		      let data = bytes(packet, maximum: RuntimeLimits.response, maximumFields: 6) else {
			return nil
		}
		return RuntimeReply(
			data: data,
			failure: failure == 0 ? nil : failures[Int(failure) - 1],
			processID: pid,
			peakPhysicalFootprint: packet["peak"],
			stateChanged: changed
		)
	}
	static func bytes(_ packet: XPCDictionary, maximum: Int, maximumFields: Int = 4) -> Data? {
		packet.withUnsafeUnderlyingDictionary { dictionary in
			guard xpc_dictionary_get_count(dictionary) <= maximumFields else {
				return nil
			}
			return bytes(xpc_dictionary_get_value(dictionary, "data"), maximum: maximum)
		}
	}
	private static func bytes(_ object: xpc_object_t?, maximum: Int) -> Data? {
		guard let object, xpc_get_type(object) == XPC_TYPE_DATA else {
			return nil
		}
		let count = xpc_data_get_length(object)
		guard count <= maximum else {
			return nil
		}
		if count == 0 {
			return Data()
		}
		guard let pointer = xpc_data_get_bytes_ptr(object) else {
			return nil
		}
		let immutableBytes = NSData(
			bytesNoCopy: UnsafeMutableRawPointer(mutating: pointer),
			length: count
		) { [object] _, _ in
			withExtendedLifetime(object) {}
		}
		return Data(referencing: immutableBytes)
	}
	private static func packet(kind: Kind, data: Data) -> XPCDictionary {
		var packet = XPCDictionary()
		packet["kind"] = kind.rawValue
		packet.withUnsafeUnderlyingDictionary { write(data, into: $0, key: "data") }
		return packet
	}
	private static func write(_ data: Data, into dictionary: xpc_object_t, key: String) {
		data.withUnsafeBytes { bytes in
			xpc_dictionary_set_data(dictionary, key, bytes.baseAddress, bytes.count)
		}
	}
}
