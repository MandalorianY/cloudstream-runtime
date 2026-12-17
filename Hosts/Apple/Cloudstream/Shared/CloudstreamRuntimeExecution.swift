import Foundation
import CloudstreamRuntime
import ExtensionRuntime

// OpaquePointer lacks Sendable. The immutable handle owns a Rust Arc; Rust locks each
// preparation slot independently. The client retains the handle until all calls return.
// swiftlint:disable:next no_unchecked_sendable
final class RuntimeProgramCache: @unchecked Sendable {
	let handle = er_program_cache_new()
	deinit { er_program_cache_free(handle) }
}

/// Contains every archive parser, DEX VM, native bridge, and JavaScript engine lifetime.
struct CloudstreamRuntimeExecution: RuntimeHelperExecuting {
	let network: (any RuntimeHTTPBroker)?
	let storageRoot: URL?
	var cache: RuntimeProgramCache?
	var grantedServices: RuntimeServices = .all
	var requiredServices: RuntimeServices = []
	var shouldStop: (@Sendable (Int) -> Bool)?
	var shouldStopExactAllocation: (@Sendable (Int) -> Bool)?
	func perform(
		_ request: RuntimeHelperRequest,
		isCancelled: @escaping @Sendable () -> Bool
	) async throws -> RuntimeExecutionResult {
		guard er_runtime_abi_version() == ER_ABI_VERSION else {
			throw RuntimeHelperReply.Failure.unavailable
		}
		let data: Data
		var changed: UInt8 = 0
		switch request.kind {
		case .archive:
			data = try CS3ArchiveInspection.inspect(request.package)

		case .discover,
		     .execute:
			if request.kind == .discover,
			   request.fingerprint?.utf8.count != 64 {
				throw RuntimeHelperReply.Failure.invalidManifest
			}
			let result = try await execute(request, isCancelled: isCancelled)
			changed = result.stateChanged ? 1 : 0
			data = result.data
			if request.kind == .discover, let failure = try? JSONDecoder().decode(Rejection.self, from: data) {
				throw failure.failure
			}

		case .inspect: data = try inspect(request)

		default: throw RuntimeHelperReply.Failure.unavailable
		}
		return RuntimeExecutionResult(data: data, stateChanged: changed != 0)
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
		_ request: RuntimeHelperRequest,
		isCancelled: @escaping @Sendable () -> Bool
	) async throws -> RuntimeExecutionResult {
		// Explicit SDK inputs remain invocation-local. The bundled path shares
		// one verified, immutable set of mappings across all workers.
		if request.libraries.isEmpty, CS3MappedSDK.shared == nil {
			throw RuntimeHelperReply.Failure.unavailable
		}
		guard let pool = NativeExecutor.shared.handle else {
			throw RuntimeHelperReply.Failure.unavailable
		}
		let exchange = Unmanaged.passRetained(RuntimeCallbackExchange(
			network: network,
			shouldStop: shouldStop,
			shouldStopExactAllocation: shouldStopExactAllocation,
			isCancelled: isCancelled
		))
		defer { exchange.release() }
		let user = exchange.toOpaque()
		let memoryPressure: ERMemoryPressureCallback = { bytes, user in
			guard let user else {
				return 0
			}
			let callback = Unmanaged<RuntimeCallbackExchange>.fromOpaque(user).takeUnretainedValue()
			return callback.exceedsBudget(reserving: bytes) ? 1 : 0
		}
		let exactMemoryPressure: ERMemoryPressureCallback = { bytes, user in
			guard let user else {
				return 0
			}
			let callback = Unmanaged<RuntimeCallbackExchange>.fromOpaque(user).takeUnretainedValue()
			return callback.exceedsExactBudget(reserving: bytes) ? 1 : 0
		}
		let expected = request.fingerprint ?? ""
		guard expected
			.isEmpty ||
			(expected.utf8.count == 64 && expected.utf8
				.allSatisfy { (48 ... 57).contains($0) || (97 ... 102).contains($0) }) else {
			throw RuntimeHelperReply.Failure.invalidManifest
		}
		let directory = try privateFilesDirectory(for: request, identity: request.storageIdentity, expected: expected)
		defer { withExtendedLifetime(cache) {} }
		var services = ERHostServices()
		services.cache = cache?.handle
		services.user = user
		services.device = Self.device
		services.available = network?.availableServices.rawValue ?? 0
		services.submit = exchange.takeUnretainedValue().submit
		services.memoryPressure = shouldStop == nil ? nil : memoryPressure
		services.exactMemoryPressure = shouldStopExactAllocation == nil ? nil : exactMemoryPressure
		services.cancelled = { user in
			guard let user else {
				return 1
			}
			return Unmanaged<RuntimeCallbackExchange>.fromOpaque(user).takeUnretainedValue().isCancelled() ? 1 : 0
		}
		return try await withCheckedThrowingContinuation { continuation in
			exchange.takeUnretainedValue().completion = continuation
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
										er_executor_submit(pool, &input, &services, &policy, { output, context in
											guard let context else {
												er_runtime_string_free(output.data)
												return
											}
											let exchange = Unmanaged<RuntimeCallbackExchange>.fromOpaque(context)
												.takeUnretainedValue()
											exchange.finish(output)
										}, user)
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
		let failure: RuntimeHelperReply.Failure
	}

	private func fingerprint(_ bytes: Data) throws -> String {
		try bytes.withUnsafeBytes { buffer in
			guard let digest = er_runtime_fingerprint(buffer.bindMemory(to: UInt8.self).baseAddress, buffer.count)
			else {
				throw RuntimeHelperReply.Failure.invalidArchive
			}
			defer { er_runtime_string_free(digest) }
			return String(cString: digest)
		}
	}

	private func privateFilesDirectory(
		for request: RuntimeHelperRequest,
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
	private func inspect(_ request: RuntimeHelperRequest) throws -> Data {
		guard let sdk = request.libraries.first else {
			throw RuntimeHelperReply.Failure.unavailable
		}
		let expected = try JSONDecoder().decode(CS3InspectionRequest.self, from: request.request)
		let archive = try JSONDecoder().decode(
			CS3ArchiveInspection.self,
			from: CS3ArchiveInspection.inspect(request.package)
		)
		guard archive.manifest == expected.manifest, archive.fingerprint == expected.fingerprint else {
			throw RuntimeHelperReply.Failure.invalidManifest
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
		return try Self.consume(output)
	}
	fileprivate static func consume(_ output: UnsafeMutablePointer<CChar>?, length: Int? = nil) throws -> Data {
		guard let output else {
			throw RuntimeHelperReply.Failure.unavailable
		}
		let count = length ?? strnlen(output, RuntimeHelperLimits.response + 1)
		guard count <= RuntimeHelperLimits.response else {
			er_runtime_string_free(output)
			throw RuntimeHelperReply.Failure.tooLarge
		}
		return Data(bytesNoCopy: UnsafeMutableRawPointer(output), count: count, deallocator: .custom { pointer, _ in
			er_runtime_string_free(pointer.assumingMemoryBound(to: CChar.self))
		})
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

// Rust owns the bounded, thread-safe worker lanes. Swift never moves a parked VM.
// swiftlint:disable:next no_unchecked_sendable
private final class NativeExecutor: @unchecked Sendable {
	static let shared = NativeExecutor()
	let handle = er_executor_create(2, 32 * 1024 * 1024)
	deinit { er_executor_destroy(handle) }
}

private final class RuntimeCallbackExchange {
	var completion: CheckedContinuation<RuntimeExecutionResult, any Error>?
	func finish(_ output: ERResult) {
		do {
			if RuntimeStatus(rawValue: output.code) == .integrityMismatch {
				er_runtime_string_free(output.data)
				throw RuntimeHelperReply.Failure.invalidManifest
			}
			let data = try CloudstreamRuntimeExecution.consume(output.data, length: output.length)
			completion?.resume(returning: RuntimeExecutionResult(data: data, stateChanged: output.changed != 0))
		} catch {
			completion?.resume(throwing: error)
		}
	}

	var submit: ERSubmitV1? {
		guard network != nil else {
			return nil
		}
		return { input, command, ticket, user in
			guard let user,
			      let network = Unmanaged<RuntimeCallbackExchange>.fromOpaque(user).takeUnretainedValue().network else {
				er_runtime_complete_v1(ticket, nil, 0, nil, 0, 0)
				return
			}
			guard let ticket else {
				if let command = command?.pointee, let bytes = command.data {
					let data = Data(bytes: bytes, count: command.length)
					network.submit(data.isEmpty ? .cancelOutstanding : .event(data)) { _ in }
				}
				return
			}
			// Only the single-use ticket survives the submit call. Never borrow VM bytes asynchronously.
			let address = UInt(bitPattern: ticket)
			let complete: RuntimeTransportCompletion = { reply in
				reply.header.withUnsafeBytes { header in
					(reply.body ?? Data()).withUnsafeBytes { body in
						er_runtime_complete_v1(
							UnsafeMutableRawPointer(bitPattern: address),
							header.bindMemory(to: UInt8.self).baseAddress,
							header.count,
							body.bindMemory(to: UInt8.self).baseAddress,
							body.count,
							reply.body == nil ? 0 : 1
						)
					}
				}
			}
			if let input, let request = RuntimeNetworkRequest(native: input.pointee) {
				network.submit(.http(request), finish: complete)
			} else if let command = command?.pointee, let bytes = command.data {
				network.submit(.command(Data(bytes: bytes, count: command.length)), finish: complete)
			} else {
				complete(RuntimeTransportReply(header: Data()))
			}
		}
	}

	let isCancelled: @Sendable () -> Bool
	private let network: (any RuntimeHTTPBroker)?
	private let shouldStop: (@Sendable (Int) -> Bool)?
	private let shouldStopExactAllocation: (@Sendable (Int) -> Bool)?
	init(
		network: (any RuntimeHTTPBroker)?,
		shouldStop: (@Sendable (Int) -> Bool)?,
		shouldStopExactAllocation: (@Sendable (Int) -> Bool)?,
		isCancelled: @escaping @Sendable () -> Bool
	) {
		self.network = network
		self.shouldStop = shouldStop
		self.shouldStopExactAllocation = shouldStopExactAllocation
		self.isCancelled = isCancelled
	}
	func exceedsBudget(reserving bytes: Int) -> Bool {
		shouldStop?(bytes) == true
	}
	func exceedsExactBudget(reserving bytes: Int) -> Bool {
		shouldStopExactAllocation?(bytes) == true
	}

}

private extension RuntimeNetworkRequest {
	init?(native input: ERHTTPRequestV1) {
		func text(_ span: ERRuntimeBuffer) -> String {
			String(bytes: UnsafeBufferPointer(start: span.data, count: span.length), encoding: .utf8) ?? ""
		}
		let fields = UnsafeBufferPointer(start: input.headers, count: 2 * input.headerCount)
		let headers = stride(from: 0, to: fields.count, by: 2).map { [text(fields[$0]), text(fields[$0 + 1])] }
		var proxy: RuntimeProxyRoute?
		if input.proxyKind.length != 0 {
			guard let kind = RuntimeProxyRoute.Kind(rawValue: text(input.proxyKind)) else {
				return nil
			}
			proxy = RuntimeProxyRoute(kind: kind, host: text(input.proxyHost), port: input.proxyPort)
		}
		self.init(
			url: text(input.url),
			method: text(input.method),
			headers: headers,
			body: input.body.data.map { Data(bytes: $0, count: input.body.length) },
			connectTimeoutMillis: UInt32(exactly: input.connectMillis),
			readTimeoutMillis: UInt32(exactly: input.readMillis),
			followRedirects: input.followRedirects != 0,
			useCaches: input.useCaches != 0,
			proxy: proxy
		)
	}
}
