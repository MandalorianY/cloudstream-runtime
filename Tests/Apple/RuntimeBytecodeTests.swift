import Foundation
import CloudstreamRuntime
import ExtensionRuntime
import Testing

@Suite("Runtime bytecode through the Apple C bridge")
struct RuntimeBytecodeTests {
	@Test("Synthetic catalog utilities execute inside the iOS process")
	func catalogBytecode() async throws {
		let path = try fixture("catalog", extension: "cs3")
		let matching = try await evaluate(
			path: path,
			className: "Lapp/cloudstream/CatalogFixture$Utilities;",
			method: "adjacent",
			arguments: [2025, 2026]
		)
		#expect(matching as? Int == 1)
		let different = try await evaluate(
			path: path,
			className: "Lapp/cloudstream/CatalogFixture$Utilities;",
			method: "adjacent",
			arguments: [2025, 2030]
		)
		#expect(different as? Int == 0)
		let normalized = try await evaluate(
			path: path,
			className: "Lapp/cloudstream/CatalogFixture$Utilities;",
			method: "compact",
			arguments: ["  Hello : World !  "]
		)
		#expect(normalized as? String == "Hello:World!")
	}

	@Test("Inherited fields retain their declaring class and primitive defaults")
	func fieldOwnership() async throws {
		let value = try await evaluate(
			path: fixture("runtime-fixture", extension: "dex"),
			className: "Lapp/cloudstream/RuntimeFixture;",
			method: "fields",
			arguments: []
		)
		#expect(value as? Int == 1129)
	}

	@Test("Dalvik long shift accepts a 32-bit distance")
	func longShift() async throws {
		let value = try await evaluate(
			path: fixture("runtime-fixture", extension: "dex"),
			className: "Lapp/cloudstream/RuntimeFixture;",
			method: "longShift",
			arguments: []
		)
		#expect(value as? Int == 939_524_096)
	}

	@Test("An extension loop stops at the instruction budget", .timeLimit(.minutes(1)))
	func executionBound() async throws {
		await #expect(throws: RuntimeTestError.self) {
			try await evaluate(
				path: fixture("runtime-fixture", extension: "dex"),
				className: "Lapp/cloudstream/RuntimeFixture;",
				method: "loopForever",
				arguments: []
			)
		}
	}

	private func fixture(_ name: String, extension fileExtension: String) throws -> String {
		let bundle = Bundle(for: RuntimeFixtureAnchor.self)
		return try #require(bundle.url(forResource: name, withExtension: fileExtension)).path
	}

	@concurrent
	private func evaluate(
		path: String,
		className: String,
		method: String,
		arguments: [any Sendable]
	) async throws -> (any Sendable)? {
		let request = try JSONSerialization.data(withJSONObject: [
			"class": className,
			"method": method,
			"arguments": arguments
		])
		let json = try #require(String(data: request, encoding: .utf8))
		let buffer = try #require(path.withCString { path in json.withCString { cs_runtime_evaluate(path, $0) } })
		defer { er_runtime_string_free(buffer) }
		let response = try #require(JSONSerialization
			.jsonObject(with: Data(String(cString: buffer).utf8)) as? [String: Any])
		if let error = response["error"] as? String {
			throw RuntimeTestError.execution(error)
		}
		if let value = response["value"] as? String {
			return value
		}
		if let value = response["value"] as? Int {
			return value
		}
		return nil
	}
}

private final class RuntimeFixtureAnchor: NSObject {}
private enum RuntimeTestError: Error { case execution(String) }
