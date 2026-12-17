import Foundation
import Synchronization

/// No attacker-controlled path crosses the process boundary.
enum RuntimePackageSnapshot {
	@concurrent
	static func request(
		kind: RuntimeHelperRequest.Kind,
		packagePath: String,
		cache: RuntimePackageCache? = nil,
		fingerprint: String? = nil,
		storageIdentity: String? = nil,
		libraryPaths: [String],
		request: Data,
		executionTimeoutMillis: Int? = nil
	) async throws -> RuntimeHelperRequest {
		guard libraryPaths.count <= RuntimeHelperLimits.libraryCount else {
			throw RuntimeHostError.tooLarge
		}
		var libraries: [Data] = []
		var remaining = RuntimeHelperLimits.libraries
		for path in libraryPaths {
			let library = try read(path: path, maximum: min(RuntimeHelperLimits.library, remaining))
			remaining -= library.count
			libraries.append(library)
		}
		let package: Data = if let cache, let fingerprint, !fingerprint.isEmpty {
			try cache.load(path: packagePath, fingerprint: fingerprint)
		} else {
			try read(path: packagePath)
		}
		return RuntimeHelperRequest(
			kind: kind,
			package: package,
			libraries: libraries,
			request: request,
			fingerprint: fingerprint,
			storageIdentity: storageIdentity,
			executionTimeoutMillis: executionTimeoutMillis
		)
	}
	static func read(path: String, maximum: Int = RuntimeHelperLimits.package) throws -> Data {
		try Task.checkCancellation()
		let url = URL(fileURLWithPath: path)
		let scoped = url.startAccessingSecurityScopedResource()
		defer { if scoped {
			url.stopAccessingSecurityScopedResource()
		} }
		let handle = try FileHandle(forReadingFrom: url)
		defer { try? handle.close() }
		let data = try handle.read(upToCount: maximum + 1) ?? Data()
		guard data.count <= maximum else {
			throw RuntimeHostError.tooLarge
		}
		try Task.checkCancellation()
		return data
	}
}

/// One bounded slot per host. File metadata only invalidates reuse; the adapter
/// must still verify the bytes against the pinned fingerprint on every invocation.
final class RuntimePackageCache: Sendable {
	private struct Revision: Equatable {
		let path: String
		let fingerprint: String
		let device: UInt64
		let file: UInt64
		let size: UInt64
		let modified: Date

		init?(path: String, fingerprint: String) {
			guard let info = try? FileManager.default.attributesOfItem(atPath: path),
			      info[.type] as? FileAttributeType == .typeRegular,
			      let device = info[.systemNumber] as? NSNumber,
			      let file = info[.systemFileNumber] as? NSNumber,
			      let size = info[.size] as? NSNumber,
			      let modified = info[.modificationDate] as? Date else {
				return nil
			}
			self.path = path
			self.fingerprint = fingerprint
			self.device = device.uint64Value
			self.file = file.uint64Value
			self.size = size.uint64Value
			self.modified = modified
		}
	}

	private let latest = Mutex<(Revision, Data)?>(nil)

	func load(path: String, fingerprint: String) throws -> Data {
		try Task.checkCancellation()
		guard let revision = Revision(path: path, fingerprint: fingerprint),
		      revision.size <= 4 * 1024 * 1024 else {
			latest.withLock { $0 = nil }
			return try RuntimePackageSnapshot.read(path: path)
		}
		if let hit = latest.withLock({ $0?.0 == revision ? $0?.1 : nil }) {
			return hit
		}
		let bytes = try RuntimePackageSnapshot.read(path: path)
		if revision.size == bytes.count, revision == Revision(path: path, fingerprint: fingerprint) {
			latest.withLock { $0 = (revision, bytes) }
		}
		return bytes
	}
}
