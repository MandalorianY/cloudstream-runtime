import Foundation
import CloudstreamRuntime

/// Normalize a captured SDK value for offline replay. Live execution already does this in Rust.
enum CS3CapturedResult {
	static func normalize(_ input: Data) throws -> Data {
		let result = input.withUnsafeBytes { bytes in
			cs_runtime_normalize(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count)
		}
		guard let result else {
			throw RuntimeHostError.unavailable
		}
		defer { er_runtime_string_free(result) }
		return Data(bytes: result, count: strlen(result))
	}
}
