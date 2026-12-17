import Foundation

enum BrowserRendererError: Error { case invalidCommand }

/// Pending browser promises are scoped to one page, bounded, and completed exactly once.
@MainActor
final class BrowserResourceInterception {
	typealias Reply = @MainActor @Sendable (Any?, String?) -> Void
	private struct Pending {
		let reply: Reply
		let timeout: Task<Void, Never>
	}
	private var pending: [String: Pending] = [:]

	func enqueue(_ reply: @escaping Reply) throws -> String {
		guard pending.count < 32 else {
			throw BrowserRendererError.invalidCommand
		}
		let id = UUID().uuidString
		let timeout = Task { [weak self] in
			do { try await Task.sleep(for: .seconds(45)) } catch { return }
			self?.fail(id, message: "Browser interception timed out")
		}
		pending[id] = Pending(reply: reply, timeout: timeout)
		return id
	}

	func complete(_ command: [String: Any]) throws {
		guard let id = command["id"] as? String, pending[id] != nil else {
			throw BrowserRendererError.invalidCommand
		}
		let value = command["response"]
		if let response = value as? [String: Any] {
			guard let status = response["status"] as? Int, (100 ... 599).contains(status),
			      !(300 ... 399).contains(status),
			      let reason = response["reason"] as? String, !reason.isEmpty,
			      reason.utf8.allSatisfy({ $0 >= 32 && $0 < 127 }),
			      let body = response["body"] as? String, let bytes = Data(base64Encoded: body),
			      bytes.count <= 256 * 1024,
			      let pairs = response["headers"] as? [[String]], pairs.count <= 128,
			      pairs.allSatisfy({ $0.count == 2 }),
			      let encoded = try? JSONSerialization.data(withJSONObject: response), encoded.count <= 512 * 1024
			else {
				throw BrowserRendererError.invalidCommand
			}
		} else if !(value is NSNull) {
			throw BrowserRendererError.invalidCommand
		}
		let item = pending.removeValue(forKey: id)
		item?.timeout.cancel()
		item?.reply(value, nil)
	}

	func close() {
		for id in Array(pending.keys) {
			fail(id, message: "Browser page closed")
		}
	}
	private func fail(_ id: String, message: String) {
		let item = pending.removeValue(forKey: id)
		item?.timeout.cancel()
		item?.reply(nil, message)
	}
}
