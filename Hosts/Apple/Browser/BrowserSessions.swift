#if os(iOS) || TV_PRIVATE_WEBKIT
import Foundation

/// Admission tickets survive suspension while profile creation is in flight.
/// Closing one scope invalidates its tickets without cancelling sibling pages.
@MainActor
final class BrowserSessions<Dialog> {
	typealias Page = BrowserPage<Dialog>
	#if (DEV || DEBUG) && os(iOS) && targetEnvironment(simulator)
	var inspectionAllowed = ProcessInfo.processInfo.environment["CLOUDSTREAM_TEST_WEB_INSPECTION"] == "1"
	#endif
	private var inspectedScopes: Set<UUID> = []
	private var pages: [String: Page] = [:]
	private var opening: [UUID: (scope: UUID, visible: Bool)] = [:]

	var hasPresenter: Bool {
		opening.values.contains(where: \.visible) || pages.values.contains(where: \.presented)
	}

	/// Snapshot the profile's live documents before a storage operation suspends.
	var activePages: [Page] {
		Array(pages.values)
	}
	var idle: Bool {
		pages.isEmpty && opening.isEmpty
	}

	func setInspection(_ enabled: Bool, scope: UUID) -> Bool {
		if enabled {
			#if (DEV || DEBUG) && os(iOS) && targetEnvironment(simulator)
			guard inspectionAllowed else {
				return false
			}
			inspectedScopes.insert(scope)
			#else
			return false
			#endif
		} else {
			inspectedScopes.remove(scope)
		}
		for slot in pages.values where slot.scope == scope {
			slot.setInspection(enabled)
		}
		return true
	}

	func reserve(scope: UUID, visible: Bool) -> UUID? {
		guard pages.count + opening.count < 2, !visible || !hasPresenter else {
			return nil
		}
		let ticket = UUID()
		opening[ticket] = (scope, visible)
		return ticket
	}

	func check(_ ticket: UUID) throws {
		try Task.checkCancellation()
		guard opening[ticket] != nil else {
			throw CancellationError()
		}
	}

	func release(_ ticket: UUID) {
		opening[ticket] = nil
	}

	func install(_ page: Page, ticket: UUID) throws -> String {
		guard opening.removeValue(forKey: ticket)?.scope == page.scope else {
			page.close()
			throw CancellationError()
		}
		let id = page.id.uuidString
		page.setInspection(inspectedScopes.contains(page.scope))
		pages[id] = page
		return id
	}

	func page(_ id: String, scope: UUID? = nil) -> Page? {
		guard let page = pages[id], scope == nil || page.scope == scope else {
			return nil
		}
		return page
	}

	func close(scope: UUID? = nil, destroy: (String) -> Void) {
		if let scope {
			inspectedScopes.remove(scope)
		} else {
			inspectedScopes.removeAll()
		}
		opening = opening.filter { scope != nil && $0.value.scope != scope }
		for (id, page) in Array(pages) where scope == nil || page.scope == scope {
			destroy(id)
		}
	}

	func remove(_ id: String) -> Page? {
		pages.removeValue(forKey: id)
	}
}
#endif
