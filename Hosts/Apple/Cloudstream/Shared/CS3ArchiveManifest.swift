import Foundation
import CloudstreamRuntime

/// The portable adapter owns ZIP bounds, manifest rules, descriptors and SHA-256.
extension CS3ArchiveInspection {
	private struct ArchiveRejection: Decodable {
		let error: RuntimeHelperReply.Failure
	}

	static func inspect(_ data: Data) throws -> Data {
		let result = data.withUnsafeBytes { bytes in
			cs_runtime_archive(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count)
		}
		guard let result else {
			throw RuntimeHelperReply.Failure.invalidArchive
		}
		defer { er_runtime_string_free(result) }
		let bytes = Data(bytes: result, count: strlen(result))
		let decoder = JSONDecoder()
		if let failure = try? decoder.decode(ArchiveRejection.self, from: bytes) {
			throw failure.error
		}
		return bytes
	}
}
