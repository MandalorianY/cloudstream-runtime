import Foundation

private struct ProbeBroker: RuntimeHTTPBroker {
	let availableServices: RuntimeServices = .http
	func cancel() {}
	func submit(_ input: RuntimeTransportInput, finish: @escaping RuntimeTransportCompletion) {
		guard case let .http(request) = input,
		      let index = (0 ..< 8).first(where: { request.url == "https://fixture.example/source/0/\($0)" })
		else {
			return finish(.unavailable)
		}
		let reply = RuntimeHTTPResponse(code: 200 + index, headers: [], body: Data([UInt8(index + 1)]))
		let response = (try? reply.parts()) ?? .unavailable
		DispatchQueue.global().async { finish(response) }
	}
}

private enum Variant: String, CS3EpisodeVariant { case dubbed = "Dubbed", subbed = "Subbed" }
private struct Presentation: Decodable {
	let manifestURL: String
	let licenseURL: String
	let certificateURL: String
	let contentIdentifier: String
}

@main
enum AppleProbe {
	private static func decodeCapture(_ data: Data, operation: String) throws {
		let decoder = JSONDecoder()
		switch operation {
		case "streams":
			let response = try decoder.decode(RuntimeEnvelope<CS3StreamResponse<Presentation>>.self, from: data)
			guard let links = response.value?.links, !links.isEmpty else {
				throw RuntimeHostError.unavailable
			}

		case "details",
		     "seasonDetails":
			_ = try decoder.decode(RuntimeEnvelope<CS3LoadResponse<Variant>>.self, from: data)

		case "search":
			_ = try decoder.decode(RuntimeEnvelope<CS3SearchResponse>.self, from: data)

		default: throw RuntimeHostError.unavailable
		}
	}

	static func main() async throws {
		let input = FileHandle.standardInput.readDataToEndOfFile()
		guard let cases = try JSONSerialization.jsonObject(with: input) as? [[String: Any]] else {
			throw RuntimeHostError.unavailable
		}
		let host = CloudstreamRuntimeExecution(network: ProbeBroker(), storageRoot: nil)
		var output: [Any] = []
		for item in cases {
			if let capture = item["capture"] {
				let data = try CS3CapturedResult.normalize(JSONSerialization.data(withJSONObject: capture))
				try decodeCapture(data, operation: item["operation"] as? String ?? "")
				try output.append(JSONSerialization.jsonObject(with: data))
				continue
			}
			guard let archive = item["archive"] as? String, let payload = item["request"] else {
				throw RuntimeHostError.unavailable
			}
			let cancelled = item["cancelled"] as? Bool == true
			let request = try RuntimeHelperRequest(
				kind: .execute,
				package: Data(contentsOf: URL(fileURLWithPath: archive)),
				libraries: [],
				request: JSONSerialization.data(withJSONObject: payload)
			)
			let result = try await host.perform(request, isCancelled: { cancelled })
			try output.append(JSONSerialization.jsonObject(with: result.data))
		}
		try FileHandle.standardOutput.write(contentsOf: JSONSerialization.data(withJSONObject: output))
	}
}
