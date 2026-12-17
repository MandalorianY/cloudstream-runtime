#if os(iOS)
import Foundation
import WebKit

protocol BrowserURLPolicy: Sendable {
	func acceptsBrowserURL(_ url: URL) -> Bool
	func validate(_ url: URL) async throws
}

@MainActor
final class BrowserNavigationPolicy: NSObject, WKNavigationDelegate, WKUIDelegate {
	static func isLocalDocument(_ url: URL) -> Bool {
		["about:blank", "about:srcdoc"].contains(url.absoluteString)
	}

	let policy: any BrowserURLPolicy
	var javascript = false
	var multipleWindows = false
	var dialogDocument: URL?
	var inlineDocument: URL?
	weak var suppliedNavigation: WKNavigation?
	private(set) var showingSuppliedHTML = false

	private func permitsDocument(_ url: URL?, mainFrame: Bool) -> Bool {
		guard mainFrame, let dialogDocument else {
			return true
		}
		guard let url,
		      var destination = URLComponents(url: url, resolvingAgainstBaseURL: false),
		      var document = URLComponents(url: dialogDocument, resolvingAgainstBaseURL: false)
		else {
			return false
		}
		destination.fragment = nil
		document.fragment = nil
		return destination == document
	}
	var event: (([String: Any]) -> Void)?
	init(policy: any BrowserURLPolicy) {
		self.policy = policy
	}

	func webView(
		_ webView: WKWebView,
		decidePolicyFor action: WKNavigationAction,
		preferences: WKWebpagePreferences
	) async -> (WKNavigationActionPolicy, WKWebpagePreferences) {
		preferences.allowsContentJavaScript = javascript
		guard let frame = action.targetFrame, let url = action.request.url,
		      permitsDocument(url, mainFrame: frame.isMainFrame) else {
			return (.cancel, preferences)
		}
		let suppliedHTML = frame.isMainFrame && inlineDocument == url
		if frame.isMainFrame {
			inlineDocument = nil
		}
		if Self.isLocalDocument(url) {
			return (.allow, preferences)
		}
		guard policy.acceptsBrowserURL(url) else {
			return (.cancel, preferences)
		}
		do {
			try await policy.validate(url)
			if !suppliedHTML {
				event?([
					"kind": "request",
					"url": url.absoluteString,
					"method": action.request.httpMethod ?? "GET",
					"headers": (action.request.allHTTPHeaderFields ?? [:]).map { [$0.key, $0.value] },
					"mainFrame": frame.isMainFrame
				])
			}
			return (.allow, preferences)
		} catch { return (.cancel, preferences) }
	}
	func webView(
		_ webView: WKWebView,
		decidePolicyFor response: WKNavigationResponse
	) async -> WKNavigationResponsePolicy {
		guard response.canShowMIMEType,
		      permitsDocument(response.response.url, mainFrame: response.isForMainFrame) else {
			return .cancel
		}
		return .allow
	}

	func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation?) {
		event?(["kind": "started", "url": webView.url?.absoluteString ?? ""])
	}
	func webView(_ webView: WKWebView, didCommit navigation: WKNavigation?) {
		showingSuppliedHTML = navigation != nil && navigation === suppliedNavigation
	}
	func webView(_ webView: WKWebView, didFinish navigation: WKNavigation?) {
		event?(["kind": "finished", "url": webView.url?.absoluteString ?? ""])
	}
	func webView(
		_ webView: WKWebView,
		didFailProvisionalNavigation navigation: WKNavigation?,
		withError error: any Error
	) {
		event?(["kind": "error"])
	}
	func webView(_ webView: WKWebView, didFail navigation: WKNavigation?, withError error: any Error) {
		event?(["kind": "error"])
	}
	func webView(
		_ webView: WKWebView,
		decideMediaCapturePermissionsFor origin: WKSecurityOrigin,
		initiatedBy frame: WKFrameInfo,
		type: WKMediaCaptureType
	) async -> WKPermissionDecision {
		.deny
	}
	func webView(
		_ webView: WKWebView,
		createWebViewWith configuration: WKWebViewConfiguration,
		for navigationAction: WKNavigationAction,
		windowFeatures: WKWindowFeatures
	) -> WKWebView? {
		nil
	}
}
#endif
