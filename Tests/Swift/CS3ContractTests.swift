import Foundation
import Testing

struct CS3ContractTests {
	@Test("Host decisions use structured issues, not diagnostic text")
	func structuredFailure() throws {
		let input = Data(
			#"{"error":"opaque","issue":{"code":"unsupportedCapability","capability":"browser","retryable":false}}"#
				.utf8
		)
		let result = try JSONDecoder().decode(RuntimeEnvelope<String>.self, from: input)
		#expect(result.issue?.code == .unsupportedCapability)
		#expect(result.issue?.capability == "browser")
		#expect(result.issue?.retryable == false)
	}

	private enum Variant: String, CS3EpisodeVariant { case dubbed = "Dubbed" }

	@Test("Catalog and episode decoding need no application models")
	func catalog() throws {
		let input = Data(#"{"name":"Sample","episodes":[{"data":"one","variant":"Dubbed"}]}"#.utf8)
		let load = try JSONDecoder().decode(CS3LoadResponse<Variant>.self, from: input)
		#expect(load.episodeLists?.count == 1)
		#expect(load.episodeLists?.first?.variant == .dubbed)
		let event = Data(#"{"runtimeEvent":{"position":3,"page":{"shelves":[]}}}"#.utf8)
		typealias Update = CS3HomeUpdate<CS3HomeResponse<String, String>>
		let update = try JSONDecoder().decode(CS3Event<Update>.self, from: event)
		#expect(update.runtimeEvent.position == 3)
	}

	@Test("Search receives an explicit continuation flag")
	func search() throws {
		for more in [false, true] {
			let data = Data(#"{"items":[],"hasNext":\#(more)}"#.utf8)
			let page = try JSONDecoder().decode(CS3SearchResponse.self, from: data)
			#expect(page.hasNext == more)
		}
	}

	@Test("Malformed siblings do not erase valid links; a wholly invalid batch fails")
	func links() throws {
		typealias Response = CS3StreamResponse<String>
		let data = Data(
			#"{"links":[{},{"name":"Link","url":"opaque","type":"DASH","deliveryID":"link","format":"dash"}]}"#
				.utf8
		)
		let result = try JSONDecoder().decode(Response.self, from: data)
		#expect(result.links.count == 1)
		#expect(result.links.first?.type == "DASH")
		#expect(throws: DecodingError.self) {
			try JSONDecoder().decode(Response.self, from: Data(#"{"links":[{}]}"#.utf8))
		}
	}
}
