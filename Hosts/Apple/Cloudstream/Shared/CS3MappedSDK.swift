import Foundation
import CloudstreamRuntime
import ExtensionRuntime

// Only immutable NSData mappings are retained, never exposed or mutated.
// Rust borrows the byte ranges, not the table, for the process lifetime.
// swiftlint:disable:next no_unchecked_sendable
final class CS3MappedSDK: @unchecked Sendable {
	static let shared = try? CS3MappedSDK(bundle: .main)
	private let files: [NSData]

	private init(bundle: Bundle) throws {
		let root = bundle.bundleURL.pathExtension == "appex"
			? bundle.bundleURL.deletingLastPathComponent().deletingLastPathComponent()
			: bundle.bundleURL
		files = try CS3Libraries.names.map { name in
			try NSData(contentsOf: root.appendingPathComponent(name + ".dex"), options: .alwaysMapped)
		}
		let buffers = files.map {
			ERRuntimeBuffer(data: $0.bytes.assumingMemoryBound(to: UInt8.self), length: $0.length)
		}
		let installed = buffers.withUnsafeBufferPointer {
			cs_runtime_install_sdk($0.baseAddress, $0.count)
		}
		guard installed == 1 else {
			throw RuntimeHelperReply.Failure.unavailable
		}
	}
}
