import Foundation
import CloudstreamRuntime
import ExtensionRuntime

/// Contains every archive parser, DEX VM, native bridge, and JavaScript engine lifetime.
struct CloudstreamRuntimeExecution: RuntimeHostExecuting {
	let network: (any RuntimeHTTPBroker)?
	let storageRoot: URL?
	var executor: CS3NativeExecutor = .shared
	var cache: CS3ProgramCache?
	var grantedServices: RuntimeServices = .all
	var requiredServices: RuntimeServices = []
	var shouldStop: (@Sendable (Int) -> Bool)?
	var shouldStopExactAllocation: (@Sendable (Int) -> Bool)?
	func perform(
		_ request: RuntimeRequest,
		isCancelled: @escaping @Sendable () -> Bool
	) async throws -> RuntimeExecutionResult {
		guard er_runtime_abi_version() == ER_ABI_VERSION else {
			throw RuntimeReply.Failure.unavailable
		}
		let data: Data
		var changed = false
		switch request.kind {
		case .archive:
			data = try CS3ArchiveInspection.inspect(request.package)

		case .discover,
		     .execute:
			if request.kind == .discover,
			   request.fingerprint?.utf8.count != 64 {
				throw RuntimeReply.Failure.invalidManifest
			}
			let result = try await executor.admission.withPermit(phase: .nativeGate) {
				// Rust translates broker cancellation into the adapter's structured response.
				try await execute(request, isCancelled: isCancelled)
			}
			changed = result.stateChanged
			data = result.data
			if request.kind == .discover, let failure = try? JSONDecoder().decode(Rejection.self, from: data) {
				throw failure.failure
			}

		case .updateRequirements:
			data = try await executor.admission.withPermit(phase: .nativeGate) {
				guard !isCancelled() else {
					throw CancellationError()
				}
				guard let expected = request.fingerprint, try fingerprint(request.package) == expected else {
					throw RuntimeReply.Failure.invalidManifest
				}
				guard CS3MappedSDK.shared != nil else {
					throw RuntimeReply.Failure.unavailable
				}
				let output = request.package.withUnsafeBytes { bytes in
					cs_runtime_update_requirements(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count)
				}
				let result = try RuntimeNativeOutput.consume(output)
				guard !isCancelled() else {
					throw CancellationError()
				}
				return result
			}

		case .inspect: data = try inspect(request)

		default: throw RuntimeReply.Failure.unavailable
		}
		return RuntimeExecutionResult(data: data, stateChanged: changed)
	}
	private static var device: ERDeviceProfile {
		#if os(tvOS)
		ERDeviceProfile(television: 1, touchscreen: 0)
		#elseif os(iOS)
		ERDeviceProfile(television: 0, touchscreen: 1)
		#else
		ERDeviceProfile(television: 0, touchscreen: 0)
		#endif
	}

	private func execute(
		_ request: RuntimeRequest,
		isCancelled: @escaping @Sendable () -> Bool
	) async throws -> RuntimeExecutionResult {
		let started = RuntimeRequestAdmission.observeTiming.map { _ in ContinuousClock.now }
		defer {
			if let started {
				RuntimeRequestAdmission.observeTiming?(.nativeExecution, started.duration(to: .now))
			}
		}
		// Explicit SDK inputs remain invocation-local. The bundled path shares
		// one verified, immutable set of mappings across all workers.
		if request.libraries.isEmpty, CS3MappedSDK.shared == nil {
			throw RuntimeReply.Failure.unavailable
		}
		guard let pool = executor.handle else {
			throw RuntimeReply.Failure.unavailable
		}
		let expected = request.fingerprint ?? ""
		guard expected
			.isEmpty ||
			(expected.utf8.count == 64 && expected.utf8
				.allSatisfy { (48 ... 57).contains($0) || (97 ... 102).contains($0) }) else {
			throw RuntimeReply.Failure.invalidManifest
		}
		let directory = try privateFilesDirectory(for: request, identity: request.storageIdentity, expected: expected)
		defer { withExtendedLifetime(cache) {} }
		return try await withCheckedThrowingContinuation { continuation in
			let callbacks = CS3CallbackExchange(
				network: network,
				shouldStop: shouldStop,
				shouldStopExactAllocation: shouldStopExactAllocation,
				isCancelled: isCancelled,
				completion: continuation
			)
			var services = callbacks.makeServices()
			services.cache = cache?.handle
			services.device = Self.device
			expected.withCString { digest in
				directory.withCString { files in
					CS3AdapterContract.identifier.withCString { adapter in
						withBuffers(request.libraries) { buffers in
							request.request.withUnsafeBytes { bytes in
								(request.kind == .discover ? "discover" : "").withCString { operation in
									buffers.withUnsafeBufferPointer { libraries in
										var input = ERInvocation(
											adapter: adapter,
											package: ownedBuffer(request.package),
											libraries: libraries.baseAddress,
											count: libraries.count,
											request: ERRuntimeBuffer(
												data: bytes.bindMemory(to: UInt8.self).baseAddress,
												length: bytes.count
											),
											expected: digest,
											requiredOperation: operation
										)
										var policy = ERExecutionPolicy(
											granted: grantedServices.rawValue,
											required: requiredServices.rawValue,
											privateFiles: files,
											timezoneMode: UInt8(ER_TIMEZONE_SYSTEM)
										)
										er_executor_submit(
											pool,
											&input,
											&services,
											&policy,
											CS3CallbackExchange.finish,
											services.user
										)
									}
								}
							}
						}
					}
				}
			}
		}
	}

	private struct Rejection: Decodable {
		let failure: RuntimeReply.Failure
	}

	private func fingerprint(_ bytes: Data) throws -> String {
		try bytes.withUnsafeBytes { buffer in
			guard let digest = er_runtime_fingerprint(buffer.bindMemory(to: UInt8.self).baseAddress, buffer.count)
			else {
				throw RuntimeReply.Failure.invalidArchive
			}
			defer { er_runtime_string_free(digest) }
			return String(cString: digest)
		}
	}

	private func privateFilesDirectory(
		for request: RuntimeRequest,
		identity: String?,
		expected: String
	) throws -> String {
		guard let root = storageRoot else {
			return ""
		}
		// Discovery supplies a canonical hex digest. Rust checks it before opening private files.
		let key: String = if let identity {
			try fingerprint(Data(identity.utf8))
		} else {
			try expected.isEmpty ? fingerprint(request.package) : expected
		}
		return root.appending(component: key, directoryHint: .isDirectory)
			.path
	}
	private func inspect(_ request: RuntimeRequest) throws -> Data {
		guard let sdk = request.libraries.first else {
			throw RuntimeReply.Failure.unavailable
		}
		let expected = try JSONDecoder().decode(CS3InspectionRequest.self, from: request.request)
		let archive = try JSONDecoder().decode(
			CS3ArchiveInspection.self,
			from: CS3ArchiveInspection.inspect(request.package)
		)
		guard archive.manifest == expected.manifest, archive.fingerprint == expected.fingerprint else {
			throw RuntimeReply.Failure.invalidManifest
		}
		// Rust shares the verified main DEX only when it matches the supplied SDK.
		// A missing bundle still permits the original explicit-SDK inspection.
		_ = CS3MappedSDK.shared
		let descriptor = archive.descriptor
		let output = request.package.withUnsafeBytes { package in
			sdk.withUnsafeBytes { sdk in
				descriptor.withCString { descriptor in
					cs_runtime_inspect_data(
						package.bindMemory(to: UInt8.self).baseAddress,
						package.count,
						sdk.bindMemory(to: UInt8.self).baseAddress,
						sdk.count,
						descriptor
					)
				}
			}
		}
		return try RuntimeNativeOutput.consume(output)
	}
	/// Each borrow remains live until the deepest synchronous native invocation returns.
	private func withBuffers<T>(
		_ data: [Data],
		index: Int = 0,
		buffers: [ERRuntimeBuffer] = [],
		body: ([ERRuntimeBuffer]) -> T
	) -> T {
		guard index < data.count else {
			return body(buffers)
		}
		return data[index].withUnsafeBytes { bytes in
			withBuffers(
				data,
				index: index + 1,
				buffers: buffers + [ERRuntimeBuffer(
					data: bytes.bindMemory(to: UInt8.self).baseAddress,
					length: bytes.count
				)],
				body: body
			)
		}
	}
}
private nonisolated func ownedBuffer(_ data: Data) -> ERRuntimePackage {
	let snapshot = data as NSData
	return ERRuntimePackage(
		data: snapshot.bytes.assumingMemoryBound(to: UInt8.self),
		length: snapshot.length,
		owner: Unmanaged.passRetained(snapshot).toOpaque(),
		release: { pointer in
			if let pointer {
				Unmanaged<NSData>.fromOpaque(pointer).release()
			}
		}
	)
}
