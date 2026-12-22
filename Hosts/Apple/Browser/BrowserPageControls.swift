#if os(iOS) || TV_PRIVATE_WEBKIT
import Foundation
import WebKit

extension BrowserPage {
	func setWindowVisibility(_ command: BrowserPayload) throws {
		guard let visible = command.fields["visible"] as? Bool else {
			throw BrowserRendererError.invalidCommand
		}
		page.isHidden = !visible
	}

	func setInspection(_ enabled: Bool) {
		#if (DEV || DEBUG) && os(iOS) && targetEnvironment(simulator)
		page.isInspectable = enabled
		#endif
	}

	/// Android exposes display pixels. UIKit scrolls in points, including
	/// adjusted insets and transient rubber-band overscroll.
	func viewport(_ command: BrowserPayload, density: CGFloat) throws -> BrowserReply {
		let view = page.scrollView
		let inset = view.adjustedContentInset
		let maxY = max(0, view.contentSize.height + inset.top + inset.bottom - view.bounds.height)
		let maxX = max(0, view.contentSize.width + inset.left + inset.right - view.bounds.width)
		if command.fields["dx"] != nil || command.fields["dy"] != nil {
			guard let deltaX = command.fields["dx"] as? Int32, let deltaY = command.fields["dy"] as? Int32 else {
				throw BrowserRendererError.invalidCommand
			}
			let offsetX = view.contentOffset.x + inset.left + CGFloat(deltaX) / density
			let offsetY = view.contentOffset.y + inset.top + CGFloat(deltaY) / density
			view.setContentOffset(CGPoint(
				x: min(maxX, max(0, offsetX)) - inset.left,
				y: min(maxY, max(0, offsetY)) - inset.top
			), animated: false)
		}
		func pixels(_ points: CGFloat) -> Int {
			Int(min(CGFloat(Int32.max), max(0, points * density)).rounded())
		}
		let offsetY = min(maxY, view.contentOffset.y + inset.top)
		var scale = page.pageZoom * density
		#if os(iOS)
		scale *= view.zoomScale
		#endif
		return .environment(["y": pixels(offsetY), "maxY": pixels(maxY), "scale": scale])
	}

	/// Bounded, opaque sRGB output from the page itself, never a screen capture.
	func pagePixels(density: CGFloat) async throws -> BrowserReply {
		#if os(iOS)
		let source = page
		let bounds = source.bounds
		let address = source.url
		guard !isClosed, !presented, !hasPresented, source.window == nil, !source.isLoading,
		      source.configuration.websiteDataStore.isPersistent == false,
		      address != nil, bounds.width > 0, bounds.height > 0,
		      (1 ... 16384).contains(bounds.width * density), (1 ... 16384).contains(bounds.height * density) else {
			throw BrowserRendererError.invalidCommand
		}
		let factor = min(density, sqrt(160000 / (bounds.width * bounds.height)))
		let width = max(1, Int(bounds.width * factor))
		let height = max(1, Int(bounds.height * factor))
		let options = WKSnapshotConfiguration()
		options.rect = bounds
		options.snapshotWidth = NSNumber(value: Double(width) / max(1, source.traitCollection.displayScale))
		let image = try await source.takeSnapshot(configuration: options)
		try Task.checkCancellation()
		guard !isClosed, source === page, page.window == nil, !hasPresented, !presented,
		      !page.isLoading, page.url == address, page.bounds == bounds, let pixels = image.cgImage,
		      let space = CGColorSpace(name: CGColorSpace.sRGB),
		      let context = CGContext(
		          data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
		          space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
		      ) else {
			throw BrowserRendererError.invalidCommand
		}
		let rect = CGRect(x: 0, y: 0, width: width, height: height)
		context.setFillColor(gray: 1, alpha: 1)
		context.fill(rect)
		context.draw(pixels, in: rect)
		guard let bytes = context.data else {
			throw BrowserRendererError.invalidCommand
		}
		return .environment([
			"w": width, "h": height,
			"viewWidth": Int((bounds.width * density).rounded()),
			"viewHeight": Int((bounds.height * density).rounded()),
			"rgba": Data(bytes: bytes, count: width * height * 4).base64EncodedString()
		])
		#else
		throw BrowserRendererError.invalidCommand
		#endif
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

	func applyPinchZoom() {
		#if os(iOS)
		page.scrollView.pinchGestureRecognizer?.isEnabled = pinchZoom
		#endif
	}
}
#endif
