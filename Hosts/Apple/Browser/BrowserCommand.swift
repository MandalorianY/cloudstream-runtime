import Foundation
import Synchronization

/// JSONSerialization without mutable options returns an immutable tree.
/// Only the renderer reads the command after it crosses actors.
final nonisolated class BrowserCommand: Sendable {
	private let fields: Mutex<[String: Any]>
	func consume() -> sending BrowserPayload {
		fields.withLock { value in
			let result = value
			value = [:]
			return BrowserPayload(fields: result)
		}
	}
	enum Operation: String {
		case localNotification
		case available, webContentsDebugging, networkPaths, displayMetrics, musicActive, defaultUserAgent, create,
		     syncCookies
		case videoDecoders, videoDecoderSize
		case cookies, setCookie, removeCookies, clearWebStorage, deleteWebSQLOrigin
		case playerVolumeStep, pagePixels, finishAlert
		case dialog, dialogTitle, settings, destroy, windowVisibility
		case currentURL, viewport, progress, canGoBack, goBack, clearHistory, reload, stop, userAgent, load, html
		case evaluate, javascript, interception, resourceResponse, script, removeScript
		case interface, removeInterface, poll
	}
	let operation: Operation
	let timeout: Double

	init?(_ data: Data) {
		guard data.count <= 512 * 1024,
		      let envelope = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
		      envelope["capability"] as? String == "browser",
		      envelope["version"] as? Int == 1,
		      let budget = envelope["timeoutMillis"] as? Int, (0 ... 25000).contains(budget),
		      let command = envelope["command"] as? [String: Any],
		      let name = command["op"] as? String, let operation = Operation(rawValue: name) else {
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

/// Consumed only on the browser actor. Renderer-specific options stay in the host.
struct BrowserPayload {
	let fields: [String: Any]
	var initiallyVisible: Bool {
		fields["initiallyVisible"] as? Bool ?? true
	}
	var url: String? {
		fields["url"] as? String
	}
	var session: String? {
		fields["session"] as? String
	}
	var value: String? {
		fields["value"] as? String
	}
	var html: String? {
		fields["html"] as? String
	}
	var enabled: Bool {
		fields["enabled"] as? Bool ?? false
	}
	var id: String? {
		fields["id"] as? String
	}
	var waitMillis: Int {
		fields["waitMillis"] as? Int ?? 0
	}
	var script: String? {
		fields["script"] as? String
	}
	var title: String? {
		fields["title"] as? String
	}
	var visible: Bool {
		fields["visible"] as? Bool ?? false
	}
	var isTitleUpdate: Bool {
		fields["op"] as? String == "dialogTitle"
	}

	var actions: [(id: UInt32, label: String)] {
		var seen = Set<UInt32>()
		let items = fields["actions"] as? [[String: Any]] ?? []
		return items.prefix(12).compactMap { item in
			guard let id = item["id"] as? UInt32, id > 0,
			      let label = item["label"] as? String, !label.isEmpty, label.utf8.count <= 160,
			      seen.insert(id).inserted else {
				return nil
			}
			return (id, label)
		}
	}

	struct Navigation {
		let method: String
		let headers: [String: String]
		let body: Data?
	}

	func navigation() throws -> Navigation {
		guard let method = fields["method"] as? String, ["GET", "POST"].contains(method),
		      let pairs = fields["headers"] as? [[String]], pairs.count <= 128,
		      pairs.allSatisfy({ $0.count == 2 }) else {
			throw BrowserRendererError.invalidCommand
		}
		var headers: [String: String] = [:]
		for pair in pairs {
			headers[pair[0]] = pair[1]
		}
		guard method == "POST" else {
			return Navigation(method: method, headers: headers, body: nil)
		}
		guard let body = fields["body"] as? String, let data = Data(base64Encoded: body),
		      data.count <= 256 * 1024 else {
			throw BrowserRendererError.invalidCommand
		}
		return Navigation(method: method, headers: headers, body: data)
	}
}

enum BrowserReply {
	case empty, available, value(String), progress(Double), flag(Bool), accepted(Bool), removed(Bool), script(String)
	case created(String, String), events([[String: Any]]), environment([String: Any])

	func encoded() throws -> Data {
		let object: [String: Any] = switch self {
		case .empty: [:]
		case .available: ["available": true]
		case let .value(value): ["value": value]
		case let .progress(fraction): ["value": fraction]
		case let .flag(flag): ["value": flag]
		case let .accepted(accepted): ["accepted": accepted]
		case let .removed(removed): ["removed": removed]
		case let .script(id): ["id": id]
		case let .created(id, agent): ["session": id, "userAgent": agent, "networkOnly": true]
		case let .events(events): ["events": events]
		case let .environment(values): values
		}
		// Standard base64 pixels contain slashes. Escaping them can exceed the wire budget.
		let data = try JSONSerialization.data(withJSONObject: object, options: .withoutEscapingSlashes)
		guard data.count <= 1024 * 1024 else {
			throw BrowserRendererError.invalidCommand
		}
		return data
	}

	static func nativeMediaRequests(_ data: Data) -> [String] {
		guard data.count <= 1024 * 1024, data.range(of: Data("nativeMedia".utf8)) != nil,
		      let reply = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
		      let events = reply["events"] as? [[String: Any]] else {
			return []
		}
		return events.compactMap { event in
			guard event["nativeMedia"] as? Bool == true, event["kind"] as? String == "request" else {
				return nil
			}
			return event["url"] as? String
		}
	}
}
