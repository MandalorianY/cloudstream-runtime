import Foundation
import Synchronization

/// JSONSerialization without mutable options returns an immutable tree.
/// Only the renderer reads the command after it crosses actors.
final nonisolated class BrowserCommand: Sendable {
	private let fields: Mutex<[String: Any]>
	func consume() -> sending [String: Any] {
		fields.withLock { value in
			let result = value
			value = [:]
			return result
		}
	}
	let operation: String
	let timeout: Double

	init?(_ data: Data) {
		guard data.count <= 512 * 1024,
		      let envelope = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
		      envelope["capability"] as? String == "browser",
		      envelope["version"] as? Int == 1,
		      let budget = envelope["timeoutMillis"] as? Int, (0 ... 25000).contains(budget),
		      let command = envelope["command"] as? [String: Any],
		      let operation = command["op"] as? String else {
			return nil
		}
		self.operation = operation
		timeout = Double(budget)
		fields = Mutex(command)
	}
}

@MainActor
protocol RuntimeBrowserCommands: Sendable {
	nonisolated var needsCookieSync: Bool { get }
	nonisolated func cachedCookieHeader(for text: String) -> String?
	func response(to data: BrowserCommand, scope: UUID) async throws -> Data
	func cookieHeader(for url: String) async throws -> String
	func close(scope: UUID)
}

extension RuntimeBrowserCommands {
	nonisolated func cachedCookieHeader(for _: String) -> String? {
		nil
	}
	func cookieHeader(for _: String) async throws -> String {
		""
	}
	nonisolated var needsCookieSync: Bool {
		true
	}
}
