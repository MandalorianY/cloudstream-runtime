#if os(iOS) || TV_PRIVATE_WEBKIT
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
	private(set) var hasPresented = false
	private(set) var isClosed = false
	var presented = true {
		didSet { hasPresented = hasPresented || presented }
	}
	var pageChanged: (() -> Void)?
	private(set) var pinchZoom = true
	private var suppressGeolocation = false
	// WebKit owns its list. Exclude old items from the guest navigation stack
	// by identity, not URL, so later visits to the same URL are independent.
	let clearedHistory = NSHashTable<WKBackForwardListItem>.weakObjects()
	private var hasLoaded = false
	private var interceptsFetch = false
	private let resources = BrowserResourceInterception()
	private let policy: any BrowserURLPolicy
	private let navigationPolicy: BrowserNavigationPolicy
	private let controller: WKUserContentController
	private let signal = RuntimeSignal()
	func finishAlert(_ command: BrowserPayload) throws {
		guard let token = command.id else {
			throw BrowserRendererError.invalidCommand
		}
		navigationPolicy.finishAlert(token)
	}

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

	#if TV_PRIVATE_WEBKIT
	private static func scriptError(_ error: any Error) -> WKErrorCode? {
		let value = error as NSError
		return value.domain == WKErrorDomain ? WKErrorCode(rawValue: value.code) : nil
	}
	#else
	private static func scriptError(_ error: any Error) -> WKError.Code? {
		(error as? WKError)?.code
	}
	#endif

	func evaluate(_ script: String) async throws -> String {
		if navigationPolicy.showingSuppliedHTML {
			// Run the extension's script in its own document without asking page code to compile a string.
			return try await withCheckedThrowingContinuation { continuation in
				page.evaluateJavaScript(script) { value, error in
					if let error, let code = Self.scriptError(error),
					   [.javaScriptExceptionOccurred, .javaScriptResultTypeIsUnsupported, .javaScriptInvalidFrameTarget]
					   .contains(code) {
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

				case let .failure(error) where Self.scriptError(error) == .javaScriptInvalidFrameTarget:
					continuation.resume(returning: "null")

				case let .failure(error): continuation.resume(throwing: error)
				}
			}
		}
	}

	/// A preference is not a location grant. Only opt out before navigation.
	private func disableGeolocation(_ command: [String: Any]) throws {
		guard command["enabled"] as? Bool == false, !hasLoaded || suppressGeolocation else {
			throw BrowserRendererError.invalidCommand
		}
		if !suppressGeolocation {
			suppressGeolocation = true
			rebuildScripts()
		}
	}

	func configure(_ command: [String: Any]) throws {
		guard let name = command["name"] as? String else {
			throw BrowserRendererError.invalidCommand
		}
		if name == "geolocation" {
			return try disableGeolocation(command)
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
		#if (DEV || DEBUG) && os(iOS) && targetEnvironment(simulator)
		let inspectable = page.isInspectable
		setInspection(false)
		#endif
		navigationPolicy.finishAlert()
		let hidden = page.isHidden
		let zoom = page.pageZoom
		let agent = page.customUserAgent
		let frame = page.frame
		page.stopLoading()
		page.navigationDelegate = nil
		page.uiDelegate = nil
		page = WKWebView(frame: frame, configuration: configuration)
		#if (DEV || DEBUG) && os(iOS) && targetEnvironment(simulator)
		setInspection(inspectable)
		#endif
		page.isHidden = hidden
		page.pageZoom = zoom
		applyPinchZoom()
		page.customUserAgent = agent
		page.navigationDelegate = navigationPolicy
		page.uiDelegate = navigationPolicy
		pageChanged?()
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
		isClosed = true
		navigationPolicy.finishAlert()
		setInspection(false)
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
		if suppressGeolocation {
			controller.addUserScript(WKUserScript(
				source: "Object.defineProperty(navigator, 'geolocation', {value: undefined, configurable: false});",
				injectionTime: .atDocumentStart,
				forMainFrameOnly: false
			))
		}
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
