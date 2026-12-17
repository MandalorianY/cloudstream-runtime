#if os(iOS)
import Foundation
import WebKit

/// The renderer owns navigation; the interpreter receives bounded, ordered events.
@MainActor
final class BrowserPage<Dialog>: NSObject, WKScriptMessageHandlerWithReply {
	let id = UUID()
	let scope: UUID
	private(set) var page: WKWebView
	var navigation: Task<Void, Never>?
	var dialogPresented = false {
		didSet {
			if dialogPresented != oldValue {
				navigationPolicy.dialogDocument = dialogPresented ? page.url : nil
			}
		}
	}
	var dialog: Dialog?
	var dialogGeneration = UUID()
	var presented = true
	var pageChanged: (() -> Void)?
	private var pinchZoom = true
	// WebKit owns its list. Exclude old items from the guest navigation stack
	// by identity, not URL, so later visits to the same URL are independent.
	private let clearedHistory = NSHashTable<WKBackForwardListItem>.weakObjects()
	private var hasLoaded = false
	private var interceptsFetch = false
	private let resources = BrowserResourceInterception()
	private let policy: any BrowserURLPolicy
	private let navigationPolicy: BrowserNavigationPolicy
	private let controller: WKUserContentController
	private let signal = RuntimeSignal()
	func waitForEvents(_ milliseconds: Int) async throws {
		let revision = signal.revision
		if events.isEmpty, !overflow, milliseconds > 0 {
			await signal.wait(after: revision, milliseconds: min(milliseconds, 5000))
			try Task.checkCancellation()
		}
	}
	private var events: [[String: Any]] = []
	private var eventBytes = 0
	private var overflow = false
	private var scripts: [String: String] = [:]
	private let channel = "native" + UUID().uuidString.replacingOccurrences(of: "-", with: "")

	init(scope: UUID, configuration: WKWebViewConfiguration, policy: any BrowserURLPolicy, frame: CGRect = .zero) {
		self.scope = scope
		self.policy = policy
		controller = configuration.userContentController
		let navigationPolicy = BrowserNavigationPolicy(policy: policy)
		self.navigationPolicy = navigationPolicy
		page = WKWebView(frame: frame, configuration: configuration)
		super.init()
		controller.addScriptMessageHandler(self, contentWorld: .page, name: channel)
		page.navigationDelegate = navigationPolicy
		page.uiDelegate = navigationPolicy
		navigationPolicy.event = { [weak self] event in
			self?.append(event)
			self?.pageChanged?()
		}
		rebuildScripts()
	}

	func clearHistory() {
		clearedHistory.removeAllObjects()
		for item in page.backForwardList.backList + page.backForwardList.forwardList {
			clearedHistory.add(item)
		}
	}

	var canGoBack: Bool {
		guard let previous = page.backForwardList.backItem else {
			return false
		}
		return page.canGoBack && !clearedHistory.contains(previous)
	}

	func goBack() {
		if canGoBack {
			page.goBack()
		}
	}

	func load(_ request: URLRequest) {
		hasLoaded = true
		navigationPolicy.inlineDocument = nil
		page.load(request)
	}

	func load(html: String, baseURL: URL) {
		hasLoaded = true
		navigationPolicy.inlineDocument = baseURL
		navigationPolicy.suppliedNavigation = page.loadHTMLString(html, baseURL: baseURL)
	}

	func evaluate(_ script: String) async throws -> String {
		if navigationPolicy.showingSuppliedHTML {
			// Run the extension's script in its own document without asking page code to compile a string.
			return try await withCheckedThrowingContinuation { continuation in
				page.evaluateJavaScript(script) { value, error in
					if let error = error as? WKError,
					   [.javaScriptExceptionOccurred, .javaScriptResultTypeIsUnsupported, .javaScriptInvalidFrameTarget]
					   .contains(error.code) {
						continuation.resume(returning: "null")
					} else if let error {
						continuation.resume(throwing: error)
					} else {
						let data = value.flatMap { try? JSONSerialization.data(
							withJSONObject: $0,
							options: [.fragmentsAllowed]
						) }
						continuation.resume(returning: data.flatMap { String(data: $0, encoding: .utf8) } ?? "null")
					}
				}
			}
		}
		return try await withCheckedThrowingContinuation { continuation in
			page.callAsyncJavaScript(
				"try { return JSON.stringify((0, eval)(source)) ?? 'null'; } catch { return 'null'; }",
				arguments: ["source": script],
				in: nil,
				in: .page
			) { result in
				switch result {
				case let .success(value):
					guard let text = value as? String else {
						continuation.resume(throwing: BrowserRendererError.invalidCommand)
						return
					}
					continuation.resume(returning: text)

				case let .failure(error as WKError) where error.code == .javaScriptInvalidFrameTarget:
					continuation.resume(returning: "null")

				case let .failure(error): continuation.resume(throwing: error)
				}
			}
		}
	}

	func configure(_ command: [String: Any]) throws {
		guard let name = command["name"] as? String else {
			throw BrowserRendererError.invalidCommand
		}
		if name == "pinchZoom" {
			guard let enabled = command["enabled"] as? Bool else {
				throw BrowserRendererError.invalidCommand
			}
			pinchZoom = enabled
			applyPinchZoom()
			return
		}
		if name == "textZoom" {
			guard let percent = command["value"] as? Int, (25 ... 500).contains(percent) else {
				throw BrowserRendererError.invalidCommand
			}
			// WebKit scales the document rather than exposing Android font scaling.
			page.pageZoom = CGFloat(percent) / 100
			return
		}
		let configuration = page.configuration
		if hasLoaded {
			let unchanged: Bool = switch name {
			case "mediaGesture":
				command["enabled"] as? Bool == !configuration.mediaTypesRequiringUserActionForPlayback.isEmpty
			case "javascriptWindows":
				command["enabled"] as? Bool == configuration.preferences.javaScriptCanOpenWindowsAutomatically
			case "multipleWindows": command["enabled"] as? Bool == navigationPolicy.multipleWindows
			case "cacheMode": command["value"] as? Int == -1
			default: false
			}
			guard unchanged else {
				throw BrowserRendererError.invalidCommand
			}
			return
		}
		switch name {
		case "mediaGesture":
			configuration.mediaTypesRequiringUserActionForPlayback = command["enabled"] as? Bool == true ? .all : []

		case "javascriptWindows":
			configuration.preferences.javaScriptCanOpenWindowsAutomatically = command["enabled"] as? Bool ?? false

		case "multipleWindows": navigationPolicy.multipleWindows = command["enabled"] as? Bool ?? false

		case "cacheMode":
			guard command["value"] as? Int == -1 else {
				throw BrowserRendererError.invalidCommand
			}

		default: throw BrowserRendererError.invalidCommand
		}
		let zoom = page.pageZoom
		let agent = page.customUserAgent
		let frame = page.frame
		page.stopLoading()
		page.navigationDelegate = nil
		page.uiDelegate = nil
		page = WKWebView(frame: frame, configuration: configuration)
		page.pageZoom = zoom
		applyPinchZoom()
		page.customUserAgent = agent
		page.navigationDelegate = navigationPolicy
		page.uiDelegate = navigationPolicy
		pageChanged?()
	}

	private func applyPinchZoom() {
		#if os(iOS)
		page.scrollView.pinchGestureRecognizer?.isEnabled = pinchZoom
		#endif
	}

	func userContentController(
		_ userContentController: WKUserContentController,
		didReceive message: WKScriptMessage,
		replyHandler: @escaping @MainActor @Sendable (Any?, String?) -> Void
	) {
		guard message.name == channel, let value = message.body as? [String: Any] else {
			replyHandler(nil, "Invalid browser message")
			return
		}
		if value["kind"] as? String == "request", let address = value["url"] as? String, let url = URL(string: address),
		   policy.acceptsBrowserURL(url) {
			var event: [String: Any] = [
				"kind": "request",
				"url": address,
				"method": value["method"] as? String ?? "GET",
				"headers": value["headers"] as? [[String]] ?? [],
				"mainFrame": false
			]
			event["nativeMedia"] = value["media"] as? Bool
			if value["deferred"] as? Bool == true, interceptsFetch, message.frameInfo.isMainFrame {
				do { event["requestID"] = try resources.enqueue(replyHandler) }
				catch { replyHandler(nil, "Browser request limit")
					return
				}
			} else {
				replyHandler(NSNull(), nil)
			}
			append(event)
			return
		}
		guard
			let name = value["name"] as? String, scripts[name] != nil,
			let method = value["method"] as? String, let arguments = value["args"] as? [Any] else {
			replyHandler(NSNull(), nil)
			return
		}
		append(["kind": "message", "name": name, "method": method, "args": arguments])
		replyHandler(NSNull(), nil)
	}

	func setInterception(_ enabled: Bool) {
		interceptsFetch = enabled
		rebuildScripts()
	}
	func resourceResponse(_ command: [String: Any]) throws {
		try resources.complete(command)
	}

	func append(_ event: [String: Any]) {
		defer { signal.notify() }
		guard let bytes = try? JSONSerialization.data(withJSONObject: event),
		      events.count < 128, bytes.count <= 65536, eventBytes + bytes.count <= 512 * 1024 else {
			overflow = true
			return
		}
		events.append(event)
		eventBytes += bytes.count
	}

	func drain() throws -> [[String: Any]] {
		guard !overflow else {
			throw BrowserRendererError.invalidCommand
		}
		defer { events = []
			eventBytes = 0
		}
		return events
	}

	func addInterface(_ command: [String: Any]) async throws {
		guard let name = command["name"] as? String, !name.isEmpty, name.utf8.count <= 128,
		      let methods = command["methods"] as? [String], !methods.isEmpty, methods.count <= 32,
		      scripts.count < 16 || scripts[name] != nil else {
			throw BrowserRendererError.invalidCommand
		}
		let names = try JSONSerialization.data(withJSONObject: [name, channel, methods])
		guard let values = String(data: names, encoding: .utf8) else {
			throw BrowserRendererError.invalidCommand
		}
		let script = """
			(() => {
			  const [name, channel, methods] = \(values);
			  const bridge = Object.create(null);
			  for (const method of methods) {
			    bridge[method] = (...args) => window.webkit.messageHandlers[channel].postMessage({name, method, args});
			  }
			  Object.defineProperty(window, name, {value:bridge, configurable:true});
			})();
			"""
		scripts[name] = script
		rebuildScripts()
		// Android exposes interfaces on the next document; document-start scripts preserve that timing.
	}

	func removeInterface(_ command: [String: Any]) async throws {
		guard let name = command["name"] as? String else {
			throw BrowserRendererError.invalidCommand
		}
		scripts[name] = nil
		rebuildScripts()
	}

	func setJavascript(_ enabled: Bool) {
		navigationPolicy.javascript = enabled
	}

	func addDocumentScript(_ command: [String: Any]) throws -> String {
		guard let script = command["script"] as? String, script.utf8.count <= 256 * 1024,
		      let rules = command["origins"] as? [String], !rules.isEmpty, rules.count <= 32, scripts.count < 16,
		      rules.allSatisfy({ $0 == "*" || URL(string: $0).map(policy.acceptsBrowserURL) == true })
		else {
			throw BrowserRendererError.invalidCommand
		}
		let data = try JSONSerialization.data(withJSONObject: rules)
		guard let values = String(data: data, encoding: .utf8) else {
			throw BrowserRendererError.invalidCommand
		}
		let id = UUID().uuidString
		scripts[id] = "if (\(values).some(rule => rule === '*' || rule === location.origin)) {\n\(script)\n}"
		rebuildScripts()
		return id
	}

	func removeDocumentScript(_ id: String) {
		scripts[id] = nil
		rebuildScripts()
	}

	func close() {
		signal.notify()
		presented = false
		dialog = nil
		resources.close()
		navigation?.cancel()
		navigation = nil
		page.stopLoading()
		page.navigationDelegate = nil
		page.uiDelegate = nil
		pageChanged = nil
		controller.removeScriptMessageHandler(forName: channel, contentWorld: .page)
		controller.removeAllUserScripts()
		events = []
		scripts = [:]
	}

	private func rebuildScripts() {
		controller.removeAllUserScripts()
		controller.addUserScript(WKUserScript(
			source: BrowserRequestScript.source(channel: channel, interceptsFetch: interceptsFetch),
			injectionTime: .atDocumentStart,
			forMainFrameOnly: true
		))
		controller.addUserScript(WKUserScript(
			source: BrowserRequestScript.frameObserver(channel: channel),
			injectionTime: .atDocumentStart,
			forMainFrameOnly: false
		))
		for script in scripts.values {
			controller.addUserScript(WKUserScript(
				source: script,
				injectionTime: .atDocumentStart,
				forMainFrameOnly: false
			))
		}
	}
}
#endif
